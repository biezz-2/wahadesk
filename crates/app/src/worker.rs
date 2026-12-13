use crate::assistant_summary::{load_saved_assistant_provider, summarize_chat_via_provider};
use crate::embedded_engine::{EmbeddedEngine, EMBEDDED_ACCOUNT_ID, EMBEDDED_INSTANCE_ID};
use crate::notify::{
    decide, DesktopNotifier, IncomingNotifyInput, NotifyClick, NotifyDecision,
    SharedNotifyState, ToastContent,
};
use crate::voice::{analyze_ogg_opus, is_ogg_opus, VOICE_MIME};
use chrono::Utc;
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc as std_mpsc;
use std::time::Duration;
use tokio::sync::mpsc as tokio_mpsc;
use uuid::Uuid;
use wahadesk_core::{
    redact_secret, validate_endpoint_url, validate_session_name, Account, Chat,
    BlockedContact, ChatAppStateMutation, ChatLabel, ChatPresence, CommunitySummary,
    ConnectionKind,
    ConnectionTestResult, CreatedChannel, EngineCapabilities, GroupMetadata,
    GroupSettingsUpdate, MediaHubItem, MediaHubSort,
    MediaHubTabKind, Message, MessageDirection, OutboundRateLimiter, SecurityEvent, SessionInfo,
    StatusPostPayload, SyncCursor, WahaInstance,
};
use wahadesk_storage::{ChatListFilter, Storage, DEFAULT_RETENTION_DAYS};
use wahadesk_waha_client::{
    parse_presence_payload, parse_reaction_payload, spawn_ws_listener, DownloadedMedia,
    KeyringStore, MessageDto, ReplyQuote, SendOutcome, StatusDto, StickerCountsDto,
    BackendKind, StickerDto, StickerPackDto, WahaClient, WsAuthMode, WsClientEvent, WsConfig,
    WsEnvelopeDto, MAX_MEDIA_BODY_BYTES,
};

/// One sticker ready for the drawer; image is None for pending/failed
/// stickers, which stay visible as placeholders with meta.error.
pub struct LoadedSticker {
    pub meta: StickerDto,
    pub image: Option<egui::ColorImage>,
}

impl std::fmt::Debug for LoadedSticker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedSticker")
            .field("sha256", &self.meta.sha256)
            .field("state", &self.meta.state)
            .field("has_image", &self.image.is_some())
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsConnectionState {
    Disconnected,
    Connected,
    Reconnecting { attempt: u32, backoff_secs: u64 },
}

/// Server JID pengguna yang sah sebagai `Participant` kutipan / sasaran DM.
/// Nama tampilan TIDAK pernah masuk daftar ini: participant harus JID.
pub(crate) const USER_JID_SERVERS: &[&str] = &[
    "s.whatsapp.net",
    "c.us",
    "lid",
    "hosted",
    "hosted.lid",
    "bot",
    "msgr",
    "interop",
];

/// Kanonisasi JID pengguna: buang suffix device (`:12`), petakan `@c.us`
/// lama ke `@s.whatsapp.net`, pertahankan `@lid` apa adanya (identitas LID
/// adalah alamat yang benar untuk addressing LID; resolusi PN wilayah S3).
/// Mengembalikan `None` untuk nama tampilan / JID grup / string tak valid.
pub(crate) fn canonical_user_jid(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let (user, server) = trimmed.rsplit_once('@')?;
    let server = server.trim().to_ascii_lowercase();
    if !USER_JID_SERVERS.contains(&server.as_str()) {
        return None;
    }
    let user = user.trim().split(':').next().unwrap_or("").trim();
    if user.is_empty()
        || !user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return None;
    }
    let server = if server == "c.us" {
        "s.whatsapp.net"
    } else {
        server.as_str()
    };
    Some(format!("{user}@{server}"))
}

pub(crate) fn is_user_jid(raw: &str) -> bool {
    canonical_user_jid(raw).is_some()
}

/// Sasaran balas terstruktur (issue 4). Memisahkan identitas protokol
/// (`participant_jid`, boleh `None` bila engine harus menyelesaikannya dari
/// cache/identitas sendiri) dari nama tampilan untuk reply bar & echo lokal.
/// `quoted_body` adalah pratinjau tampilan; `quoted_caption` caption asli
/// media (tanpa placeholder `[Foto]` dsb) untuk membangun QuotedMessage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReplyTarget {
    pub(crate) message_id: String,
    pub(crate) participant_jid: Option<String>,
    pub(crate) display_name: String,
    pub(crate) quoted_type: String,
    pub(crate) quoted_body: String,
    pub(crate) quoted_caption: Option<String>,
    pub(crate) file_name: Option<String>,
    pub(crate) mime_type: Option<String>,
    pub(crate) duration_s: Option<i64>,
}

fn strip_media_placeholder<'a>(body: &'a str, labels: &[&str]) -> Option<&'a str> {
    let body = body.trim();
    for label in labels {
        if body == *label {
            return None;
        }
        if let Some(rest) = body.strip_prefix(label) {
            let rest = rest.trim();
            if !rest.is_empty() {
                return Some(rest);
            }
            return None;
        }
    }
    if body.is_empty() {
        None
    } else {
        Some(body)
    }
}

impl ReplyTarget {
    /// Bangun dari pesan asli. `None` bila pesan ditarik / id lokal sementara
    /// (stanza belum nyata) sehingga menu "Balas" tidak menawarkan aksi mati.
    pub(crate) fn from_message(
        msg: &Message,
        chat_id: &str,
        own_jid: Option<&str>,
        display_name: &str,
    ) -> Option<Self> {
        if msg.is_revoked
            || msg.message_id.trim().is_empty()
            || msg.message_id.starts_with("local-")
        {
            return None;
        }
        let outbound = msg.direction == MessageDirection::Outbound;
        let participant_jid = if outbound {
            own_jid.and_then(canonical_user_jid)
        } else if let Some(jid) = msg.sender_jid.as_deref().and_then(canonical_user_jid) {
            Some(jid)
        } else {
            // DM: pengirim adalah lawan bicara itu sendiri. Grup tanpa
            // sender_jid: biarkan None, engine menyelesaikan dari cache
            // berdasarkan stanza id (jangan pernah memakai nama tampilan).
            canonical_user_jid(chat_id)
        };
        let display_name = if outbound {
            "Anda".to_string()
        } else {
            let d = display_name.trim();
            if d.is_empty() || d.contains('@') {
                msg.sender_phone
                    .as_deref()
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .unwrap_or("Kontak")
                    .to_string()
            } else {
                d.to_string()
            }
        };
        let (quoted_body, quoted_caption) = match msg.msg_type.as_str() {
            "image" => {
                let cap =
                    strip_media_placeholder(&msg.body, &["[Foto]", "[Gambar]"]).map(str::to_string);
                let body = match &cap {
                    Some(c) => format!("[Foto] {c}"),
                    None => "[Foto]".to_string(),
                };
                (body, cap)
            }
            "video" | "gif" => {
                let label = if msg.msg_type == "gif" {
                    "[GIF]"
                } else {
                    "[Video]"
                };
                let cap =
                    strip_media_placeholder(&msg.body, &["[Video]", "[GIF]"]).map(str::to_string);
                let body = match &cap {
                    Some(c) => format!("{label} {c}"),
                    None => label.to_string(),
                };
                (body, cap)
            }
            "sticker" => ("[Stiker]".to_string(), None),
            "document" => {
                let fname = msg
                    .file_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|f| !f.is_empty())
                    .unwrap_or_else(|| msg.body.trim());
                (format!("[Dokumen] {fname}"), None)
            }
            "audio" | "voice" => {
                let body = if msg.body.trim().starts_with('[') {
                    msg.body.trim().to_string()
                } else {
                    "[Voice Note]".to_string()
                };
                (body, None)
            }
            "location" => {
                let cap = strip_media_placeholder(&msg.body, &["[Lokasi]"]).map(str::to_string);
                let body = match &cap {
                    Some(c) => format!("[Lokasi] {c}"),
                    None => "[Lokasi]".to_string(),
                };
                (body, cap)
            }
            _ => (msg.body.clone(), None),
        };
        Some(Self {
            message_id: msg.message_id.clone(),
            participant_jid,
            display_name,
            quoted_type: msg.msg_type.clone(),
            quoted_body,
            quoted_caption,
            file_name: msg.file_name.clone().filter(|f| !f.trim().is_empty()),
            mime_type: msg.mime_type.clone().filter(|m| !m.trim().is_empty()),
            duration_s: msg.duration_s,
        })
    }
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
    RequestPairingCode {
        instance_id: String,
        session_name: String,
        phone: String,
    },
    LoadMoreChats {
        account_id: String,
        offset: usize,
    },
    LoadOlderMessages {
        account_id: String,
        chat_id: String,
        before_ts: i64,
        before_id: String,
        loaded_count: usize,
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
        /// Nama tampilan kontak/anggota bila diketahui (bukan alamat);
        /// dipakai hanya sebagai nama chat baru, tidak menimpa nama lama.
        display_name: Option<String>,
    },
    SendMessage {
        account_id: String,
        chat_id: String,
        text: String,
        reply_to: Option<ReplyTarget>,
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
        mimetype: String,
    },
    SendVoiceBytes {
        account_id: String,
        chat_id: String,
        filename: String,
        /// Byte OGG/Opus (bukan WAV); worker menolak format lain.
        bytes: Vec<u8>,
        duration_s: i64,
        /// Peaks amplitudo 0..=100 untuk field waveform AudioMessage.
        waveform: Vec<u8>,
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
        refresh: bool,
        retry_failed: bool,
    },
    LoadStatuses {
        account_id: String,
    },
    /// Muat satu halaman daftar chat (Arsip/Channel) dari engine
    /// dengan paginasi penuh, bukan filter jendela 200 teratas
    /// (issue 3).
    LoadChatPage {
        account_id: String,
        filter: ChatListFilter,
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
    /// Kirim satu toast uji berlabel jelas dari Pengaturan.
    SendTestNotification,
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
    /// Edit teks pesan sendiri (<=15 menit).
    EditMessage {
        account_id: String,
        chat_id: String,
        message_id: String,
        text: String,
    },
    /// Hapus untuk saya (app-state embedded; bukan sembunyi lokal).
    DeleteMessagesForMe {
        account_id: String,
        chat_id: String,
        message_ids: Vec<String>,
    },
    /// Teruskan asli ke chat tujuan.
    ForwardMessage {
        account_id: String,
        source_chat_id: String,
        dest_chat_id: String,
        message_id: String,
    },
    /// Semat (Some durasi detik) / lepas semat (None) pesan di chat.
    PinMessage {
        account_id: String,
        chat_id: String,
        message_id: String,
        duration_secs: Option<i64>,
    },
    SendPoll {
        account_id: String,
        chat_id: String,
        name: String,
        options: Vec<String>,
        multiple: bool,
    },
    SendLocation {
        account_id: String,
        chat_id: String,
        latitude: f64,
        longitude: f64,
        name: String,
        address: String,
    },
    SendContact {
        account_id: String,
        chat_id: String,
        name: String,
        phone: String,
    },
    LeaveGroup {
        account_id: String,
        group_jid: String,
    },
    SetContactBlocked { account_id: String, chat_id: String, blocked: bool },
    LoadBlockedContacts { account_id: String },
    CreateGroup {
        account_id: String,
        name: String,
        participants: Vec<String>,
        description: String,
        community_jid: Option<String>,
    },
    CreateCommunity { account_id: String, name: String, description: String },
    CreateChannel { account_id: String, name: String, description: String },
    PreviewGroupInvite { account_id: String, code: String },
    JoinGroup { account_id: String, code: String },
    UpdateGroupParticipants {
        account_id: String,
        group_jid: String,
        action: String,
        participants: Vec<String>,
    },
    UpdateGroupSettings {
        account_id: String,
        group_jid: String,
        settings: GroupSettingsUpdate,
    },
    FetchGroupInviteLink { account_id: String, group_jid: String, reset: bool },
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
    /// Muat konfigurasi provider tersimpan + status ada/tidaknya API key
    /// di OS Keyring (nilai key tidak pernah dikirim ke UI).
    LoadAssistantProvider,
    ClearAssistantProviderApiKey {
        secret_ref: String,
    },
    /// Ringkasan chat lewat provider AI terkonfigurasi. Worker membaca
    /// konteks dari cache lokal (chat terkunci/sekali lihat dikecualikan),
    /// membatasi jumlah pesan/karakter, lalu POST ke provider.
    SummarizeChatWithProvider {
        account_id: String,
        session_id: String,
        prompt: String,
        scope: crate::ui::assistant::SummaryScope,
        chat_id: Option<String>,
        redact: bool,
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

/// Hasil permintaan ringkasan provider. `NotConfigured` membuat UI jatuh
/// ke ringkasan lokal berlabel jujur; `Failed` ditampilkan apa adanya.
#[derive(Debug, Clone)]
pub enum AssistantSummaryOutcome {
    Provider {
        text: String,
        source_label: String,
        included_messages: usize,
        truncated: bool,
    },
    NotConfigured(String),
    Failed(String),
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
    StatusesLoadFailed(String),
    ChatPageLoaded {
        account_id: String,
        filter: ChatListFilter,
        chats: Vec<Chat>,
        truncated: bool,
    },
    ChatPageLoadFailed {
        filter: ChatListFilter,
        error: String,
    },
    /// Bendera satu chat berubah dari perangkat lain (app-state /
    /// newsletter). `muted_until`: None = tidak berubah,
    /// Some(None) = unmute, Some(Some(v)) = bisu (v=-1 selamanya).
    ChatFlagsChanged {
        account_id: String,
        chat_id: String,
        archived: Option<bool>,
        pinned: Option<bool>,
        muted_until: Option<Option<i64>>,
        is_channel: Option<bool>,
        unread_count: Option<i64>,
    },
    /// App-state full sync selesai; halaman aktif perlu dimuat ulang.
    ChatFlagsSynced {
        account_id: String,
    },
    /// Status baru masuk live; halaman Status perlu dimuat ulang.
    StatusPageStale {
        account_id: String,
    },
    /// Aktivitas channel live; halaman Channel perlu dimuat ulang.
    ChannelPageStale {
        account_id: String,
        chat_id: String,
    },
    CallsLoadFailed(String),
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
    PairingCodeLoaded {
        session_name: String,
        code: String,
        expires_in_secs: Option<u64>,
    },
    PairingCodeFailed {
        session_name: String,
        error: String,
    },
    ChatsPagination {
        account_id: String,
        total: Option<usize>,
        has_more: bool,
        next_offset: usize,
    },
    ChatsPageAppended {
        account_id: String,
        chats: Vec<Chat>,
        total: Option<usize>,
        has_more: bool,
        next_offset: usize,
    },
    ChatsPageAppendFailed {
        error: String,
    },
    MessagesPagination {
        account_id: String,
        chat_id: String,
        total: Option<usize>,
        has_more: bool,
    },
    OlderMessagesLoaded {
        account_id: String,
        chat_id: String,
        messages: Vec<Message>,
        total: Option<usize>,
        has_more: bool,
        warning: Option<String>,
    },
    OlderMessagesLoadFailed {
        chat_id: String,
        error: String,
    },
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
        /// `true` bila ini JPEGThumbnail pratinjau, bukan berkas penuh;
        /// path-nya tidak boleh dibuka sebagai media resolusi penuh.
        thumb_only: bool,
    },
    /// Kegagalan FetchMedia yang eksplisit: pratinjau yang gagal harus
    /// bisa dicoba lagi, bukan senyap dan permanen selama sesi.
    MediaFailed {
        message_id: String,
        open_after: bool,
        thumb_only: bool,
        error: String,
    },
    MediaFileReady {
        message_id: String,
        local_path: String,
    },
    AvatarLoaded {
        chat_id: String,
        image: egui::ColorImage,
    },
    StickersLoaded {
        items: Vec<LoadedSticker>,
        packs: Vec<StickerPackDto>,
        counts: StickerCountsDto,
        total: usize,
        append: bool,
        done: bool,
        error: Option<String>,
    },
    StickersFailed(String),
    StickersSyncUpdated {
        account_id: String,
    },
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
    SearchResults {
        results: Vec<Message>,
        total: i64,
    },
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
    CommunitiesFailed {
        error: String,
    },
    BlockedContactsLoaded { account_id: String, contacts: Vec<BlockedContact> },
    ContactBlockChanged { chat_id: String, blocked: bool },
    GroupCreated { account_id: String, meta: GroupMetadata, kind: String },
    ChannelCreated { account_id: String, channel: CreatedChannel },
    GroupInvitePreview { meta: GroupMetadata },
    CreateFailed { error: String },
    GroupInviteLinkLoaded { group_jid: String, link: String },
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
    AssistantProviderLoaded {
        config: Option<wahadesk_assistant::ProviderConfig>,
        has_saved_key: bool,
    },
    AssistantSummaryReady {
        session_id: String,
        outcome: AssistantSummaryOutcome,
    },
    AssistantAuditLoaded(Vec<wahadesk_storage::AiAuditRecord>),
    CallsLoaded(Vec<wahadesk_storage::CallRecord>),
    StatusNotice(String),
    Error(String),
    /// Status notifikasi desktop: Some = gagal (tampilkan di
    /// Pengaturan/banner), None = pulih/berhasil.
    NotificationStatus(Option<String>),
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
    /// Klik toast notifikasi desktop untuk dibuka UI.
    pub notify_click_rx: std_mpsc::Receiver<NotifyClick>,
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
        Some("gif") => ("gif", if ext == "mp4" || ext == "m4v" { "video/mp4" } else { "image/gif" }),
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

pub fn spawn_worker(
    ctx: egui::Context,
    db_path: PathBuf,
    notify_shared: SharedNotifyState,
) -> WorkerHandle {
    let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<AppCommand>();
    let (evt_tx, evt_rx) = std_mpsc::channel::<AppEvent>();
    let (notify_click_tx, notify_click_rx) = std_mpsc::channel::<NotifyClick>();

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
            // Notifikasi desktop diputuskan+dikirim worker agar tetap
            // jalan saat jendela diminimize (frame egui berhenti).
            let mut notifier = DesktopNotifier::new(notify_click_tx);
            let notify_wake: std::sync::Arc<dyn Fn() + Send + Sync> = {
                let ctx = ctx.clone();
                std::sync::Arc::new(move || ctx.request_repaint())
            };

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
                                handle_waha_ws_event(
                                    &storage,
                                    &inst_id,
                                    env,
                                    active_pair,
                                    &emit,
                                    &notify_shared,
                                    &mut notifier,
                                    &notify_wake,
                                )
                                .await;

                                if ev_kind == "stickers.updated" {
                                    let acc_id = format!("{inst_id}:{session_name}");
                                    emit(AppEvent::StickersSyncUpdated { account_id: acc_id });
                                }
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
                                let mut logout_err: Option<String> = None;
                                if let Some(acc) = find_account(&storage, &account_id).await {
                                    if let Ok(client) = build_client_for_instance(
                                        &storage,
                                        &keyring,
                                        embedded_api_key.as_deref(),
                                        &acc.instance_id,
                                    )
                                    .await
                                    {
                                        if let Err(e) =
                                            client.logout_session(&acc.session_name).await
                                        {
                                            logout_err = Some(e.to_string());
                                        }
                                    } else {
                                        logout_err =
                                            Some("klien engine tidak tersedia".into());
                                    }
                                    match storage.delete_account_and_data(&account_id).await {
                                        Ok(()) => emit(AppEvent::AccountWiped {
                                            account_id,
                                            guidance: match logout_err {
                                                Some(e) => format!(
                                                    "Cache lokal dihapus, tetapi logout di engine gagal: {e}"
                                                ),
                                                None => "Akun telah logout dan cache lokalnya dihapus.".into(),
                                            },
                                        }),
                                        Err(e) => emit(AppEvent::Error(format!(
                                            "Gagal menghapus data lokal akun: {e}"
                                        ))),
                                    }
                                    let instances = storage.list_instances().await.unwrap_or_default();
                                    let accounts = storage.list_accounts().await.unwrap_or_default();
                                    emit(AppEvent::LoadedState {
                                        instances,
                                        accounts,
                                        retention_days: DEFAULT_RETENTION_DAYS,
                                        media_dir: data_dir.join("media").to_string_lossy().to_string(),
                                        auto_select_account: None,
                                    });
                                } else {
                                    emit(AppEvent::Error(
                                        "Akun tidak ditemukan; logout tidak dilakukan.".into(),
                                    ));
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
                                match WahaClient::new(&base_url, kind, api_key, ca_path.as_deref())
                                    .map(|c| c.with_backend_kind(BackendKind::WahaOfficial))
                                {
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
                            AppCommand::RequestPairingCode {
                                instance_id,
                                session_name,
                                phone,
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
                                        emit(AppEvent::PairingCodeFailed {
                                            session_name,
                                            error: e,
                                        });
                                        continue;
                                    }
                                };
                                match client.request_pairing_code(&session_name, &phone).await {
                                    Ok(pc) => emit(AppEvent::PairingCodeLoaded {
                                        session_name,
                                        code: pc.code,
                                        expires_in_secs: pc.expires_in_secs,
                                    }),
                                    Err(e) => emit(AppEvent::PairingCodeFailed {
                                        session_name,
                                        error: e.to_string(),
                                    }),
                                }
                            }
                            AppCommand::LoadMoreChats { account_id, offset } => {
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::ChatsPageAppendFailed {
                                        error: "Akun tidak ditemukan; daftar chat tidak dapat dimuat lagi.".into(),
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
                                        emit(AppEvent::ChatsPageAppendFailed { error: e });
                                        continue;
                                    }
                                };
                                match client
                                    .list_chats_page_total(&acc.id, &acc.session_name, 200, offset, None)
                                    .await
                                {
                                    Ok(page) => {
                                        for c in &page.items {
                                            let _ = storage.upsert_chat(c).await;
                                        }
                                        let next_offset = offset + page.items.len();
                                        emit(AppEvent::ChatsPageAppended {
                                            account_id,
                                            chats: page.items,
                                            total: page.total,
                                            has_more: page.has_more,
                                            next_offset,
                                        });
                                    }
                                    Err(e) => {
                                        match storage.list_chats(&account_id, 200, offset as i64).await {
                                            Ok(cached) if !cached.is_empty() => {
                                                let total = storage
                                                    .count_chats(&account_id)
                                                    .await
                                                    .ok()
                                                    .map(|n| n.max(0) as usize);
                                                let next_offset = offset + cached.len();
                                                let has_more = total
                                                    .map(|t| next_offset < t)
                                                    .unwrap_or(cached.len() >= 200);
                                                emit(AppEvent::ChatsPageAppended {
                                                    account_id,
                                                    chats: cached,
                                                    total,
                                                    has_more,
                                                    next_offset,
                                                });
                                            }
                                            _ => emit(AppEvent::ChatsPageAppendFailed {
                                                error: format!("Gagal memuat chat berikutnya: {e}"),
                                            }),
                                        }
                                    }
                                }
                            }
                            AppCommand::LoadOlderMessages {
                                account_id,
                                chat_id,
                                before_ts,
                                before_id,
                                loaded_count,
                            } => {
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::OlderMessagesLoadFailed {
                                        chat_id,
                                        error: "Akun tidak ditemukan.".into(),
                                    });
                                    continue;
                                };
                                let is_remote = acc.instance_id != EMBEDDED_INSTANCE_ID;
                                let mut warning: Option<String> = None;
                                let mut remote_total: Option<usize> = None;
                                let mut remote_has_more: Option<bool> = None;
                                match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &acc.instance_id,
                                )
                                .await
                                {
                                    Ok(client) => {
                                        let page_res = if is_remote {
                                            client
                                                .list_messages_page(
                                                    &acc.id,
                                                    &acc.session_name,
                                                    &chat_id,
                                                    50,
                                                    None,
                                                    None,
                                                    loaded_count,
                                                )
                                                .await
                                        } else {
                                            client
                                                .list_messages_page(
                                                    &acc.id,
                                                    &acc.session_name,
                                                    &chat_id,
                                                    50,
                                                    None,
                                                    Some((before_ts, before_id.as_str())),
                                                    0,
                                                )
                                                .await
                                        };
                                        match page_res {
                                            Ok(page) => {
                                                remote_total = page.total;
                                                remote_has_more = Some(page.has_more);
                                                for m in &page.items {
                                                    let _ = storage.upsert_message(m).await;
                                                }
                                            }
                                            Err(e) => {
                                                warning = Some(format!(
                                                    "Riwayat lebih lama dari server gagal dimuat ({e}); menampilkan cache lokal bila ada."
                                                ));
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        warning = Some(format!(
                                            "Klien engine tidak tersedia ({e}); menampilkan cache lokal bila ada."
                                        ));
                                    }
                                }
                                match storage
                                    .list_messages_before_cursor(
                                        &account_id,
                                        &chat_id,
                                        before_ts,
                                        &before_id,
                                        50,
                                    )
                                    .await
                                {
                                    Ok(older) => {
                                        if older.is_empty() {
                                            if let Some(w) = warning {
                                                emit(AppEvent::OlderMessagesLoadFailed {
                                                    chat_id,
                                                    error: w,
                                                });
                                            } else {
                                                emit(AppEvent::OlderMessagesLoaded {
                                                    account_id,
                                                    chat_id,
                                                    messages: older,
                                                    total: remote_total,
                                                    has_more: false,
                                                    warning: None,
                                                });
                                            }
                                        } else {
                                            let local_total = storage
                                                .count_messages(&account_id, &chat_id)
                                                .await
                                                .ok()
                                                .map(|n| n.max(0) as usize);
                                            let has_more = remote_has_more.unwrap_or_else(|| {
                                                local_total
                                                    .map(|t| loaded_count + older.len() < t)
                                                    .unwrap_or(older.len() >= 50)
                                            });
                                            emit(AppEvent::OlderMessagesLoaded {
                                                account_id,
                                                chat_id,
                                                messages: older,
                                                total: remote_total.or(local_total),
                                                has_more,
                                                warning,
                                            });
                                        }
                                    }
                                    Err(e) => emit(AppEvent::OlderMessagesLoadFailed {
                                        chat_id,
                                        error: e.to_string(),
                                    }),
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

                                        if let Ok(page) = client
                                            .list_chats_page_total(
                                                &acc.id,
                                                &acc.session_name,
                                                200,
                                                0,
                                                None,
                                            )
                                            .await
                                        {
                                            for c in &page.items {
                                                let _ = storage.upsert_chat(c).await;
                                            }
                                            emit(AppEvent::ChatsPagination {
                                                account_id: account_id.clone(),
                                                total: page.total,
                                                has_more: page.has_more,
                                                next_offset: page.items.len(),
                                            });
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
                                display_name,
                            } => {
                                let normalized = normalize_chat_id(&phone_or_jid);
                                if normalized.is_empty() {
                                    emit(AppEvent::Error("Nomor WhatsApp tidak valid".into()));
                                    continue;
                                }
                                // Chat yang sudah ada dipertahankan apa adanya
                                // (nama/unread/bendera tersinkron tidak direset
                                // hanya karena dibuka dari anggota grup/kontak);
                                // chat baru memakai nama tampilan bila ada,
                                // bukan JID. Upsert hanya bila baris baru atau
                                // nama benar-benar membaik, agar bendera
                                // arsip/pin/mute tidak tertimpa default.
                                let existing = storage
                                    .get_chat(&account_id, &normalized)
                                    .await
                                    .ok()
                                    .flatten();
                                let is_new = existing.is_none();
                                let mut chat = existing.unwrap_or_else(|| Chat {
                                    account_id: account_id.clone(),
                                    chat_id: normalized.clone(),
                                    name: normalized.clone(),
                                    unread_count: 0,
                                    last_message_ts: Some(Utc::now().timestamp()),
                                    last_message_preview: None,
                                    picture_ref: None,
                                    is_archived: false,
                                    is_pinned: false,
                                    is_channel: normalized.ends_with("@newsletter"),
                                    ..Default::default()
                                });
                                let mut name_improved = false;
                                if let Some(name) = display_name
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|n| {
                                        !n.is_empty() && !n.contains('@') && *n != normalized
                                    })
                                {
                                    if chat.name == normalized || chat.name.trim().is_empty() {
                                        chat.name = name.to_string();
                                        name_improved = true;
                                    }
                                }
                                if is_new || name_improved {
                                    let _ = storage.upsert_chat(&chat).await;
                                }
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

                                let reply_quote = reply_to.as_ref().map(|r| ReplyQuote {
                                    message_id: &r.message_id,
                                    participant_jid: r.participant_jid.as_deref(),
                                    display_name: &r.display_name,
                                    quoted_type: &r.quoted_type,
                                    quoted_body: &r.quoted_body,
                                    quoted_caption: r.quoted_caption.as_deref(),
                                    file_name: r.file_name.as_deref(),
                                    mime_type: r.mime_type.as_deref(),
                                    duration_s: r.duration_s,
                                });
                                match client
                                    .send_text_with_reply(
                                        &acc.session_name,
                                        &chat_id,
                                        &text,
                                        reply_quote,
                                    )
                                    .await
                                {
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
                                            // Echo lokal wajib membawa kutipan yang
                                            // sama dengan yang dikirim, agar bubble
                                            // sendiri tetap berkutip setelah reload.
                                            quoted_id: reply_to
                                                .as_ref()
                                                .map(|r| r.message_id.clone()),
                                            quoted_sender: reply_to
                                                .as_ref()
                                                .map(|r| r.display_name.clone()),
                                            quoted_body: reply_to
                                                .as_ref()
                                                .map(|r| r.quoted_body.clone()),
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
                                if ext == "gif"
                                    && kind_override.as_deref() != Some("document")
                                {
                                    emit(AppEvent::Error(
                                        "Berkas .gif mentah belum bisa dikirim sebagai GIF (konversi belum tersedia). Kirim MP4 sebagai GIF, atau .gif sebagai dokumen.".into(),
                                    ));
                                    continue;
                                }
                                if kind_override.as_deref() == Some("gif")
                                    && ext != "mp4"
                                    && ext != "m4v"
                                {
                                    emit(AppEvent::Error(
                                        "GIF hanya bisa dari berkas MP4 (GifPlayback).".into(),
                                    ));
                                    continue;
                                }
                                let (kind, mime) =
                                    classify_media(&ext, kind_override.as_deref());
                                // Lampiran OGG/Opus yang terklasifikasi voice:
                                // hitung durasi+waveform agar AudioMessage
                                // PTT lengkap seperti voice note rekaman.
                                let voice_meta = if kind == "voice" && is_ogg_opus(&bytes) {
                                    analyze_ogg_opus(&bytes).ok()
                                } else {
                                    None
                                };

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
                                            .send_media_with_voice_meta(
                                                &acc.session_name,
                                                &chat_id,
                                                kind,
                                                &filename,
                                                mime,
                                                &bytes,
                                                &caption,
                                                voice_meta.as_ref().map(|m| {
                                                    (m.duration_s, m.waveform.as_slice())
                                                }),
                                                acc.instance_id != EMBEDDED_INSTANCE_ID,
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
                                                    duration_s: voice_meta.as_ref().map(|m| m.duration_s),
                                                    mime_type: Some(mime.to_string()),
                                                    file_name: Some(filename.clone()),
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
                                mimetype,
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
                                            Ok(bytes) if !bytes.is_empty() => {
                                                let mime = if mimetype == "image/png" {
                                                    "image/png"
                                                } else {
                                                    "image/webp"
                                                };
                                                let filename = if mime == "image/png" {
                                                    "sticker.png"
                                                } else {
                                                    "sticker.webp"
                                                };
                                                match client
                                                    .send_media(
                                                        &acc.session_name,
                                                        &chat_id,
                                                        "sticker",
                                                        filename,
                                                        mime,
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
                                            Ok(_) => emit(AppEvent::Error(
                                                "Gagal kirim stiker: file stiker kosong di cache.".into(),
                                            )),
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
                                duration_s,
                                waveform,
                            } => {
                                // Voice note wajib OGG/Opus; WAV tidak
                                // pernah dikirim menyamar sebagai voice.
                                if !is_ogg_opus(&bytes) {
                                    emit(AppEvent::Error(
                                        "Voice note bukan OGG/Opus; pengiriman dibatalkan.".into(),
                                    ));
                                    continue;
                                }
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
                                            .send_media_with_voice_meta(
                                                &acc.session_name,
                                                &chat_id,
                                                "voice",
                                                &filename,
                                                VOICE_MIME,
                                                &bytes,
                                                "",
                                                Some((duration_s, waveform.as_slice())),
                                                acc.instance_id != EMBEDDED_INSTANCE_ID,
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
                                                    duration_s: Some(duration_s),
                                                    mime_type: Some(VOICE_MIME.to_string()),
                                                    file_name: Some(filename.clone()),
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
                                let fail = |evt_tx: &std_mpsc::Sender<AppEvent>,
                                            ctx: &egui::Context,
                                            message_id: String,
                                            error: String| {
                                    let _ = evt_tx.send(AppEvent::MediaFailed {
                                        message_id,
                                        open_after,
                                        thumb_only,
                                        error,
                                    });
                                    ctx.request_repaint();
                                };
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    fail(
                                        &evt_tx,
                                        &ctx,
                                        message_id,
                                        "Akun tidak ditemukan untuk mengunduh media.".into(),
                                    );
                                    continue;
                                };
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
                                let Some(client) = client_opt else {
                                    fail(
                                        &evt_tx,
                                        &ctx,
                                        message_id,
                                        "Klien engine tidak tersedia untuk mengunduh media."
                                            .into(),
                                    );
                                    continue;
                                };
                                let evt_tx_bg = evt_tx.clone();
                                let ctx_bg = ctx.clone();
                                let sess = acc.session_name.clone();
                                let is_embedded = acc.instance_id == EMBEDDED_INSTANCE_ID;
                                let media_root = managed_media_dir.clone();
                                tokio::spawn(async move {
                                    let send_fail = |error: String| {
                                        let _ = evt_tx_bg.send(AppEvent::MediaFailed {
                                            message_id: message_id.clone(),
                                            open_after,
                                            thumb_only,
                                            error,
                                        });
                                        ctx_bg.request_repaint();
                                    };
                                    match client.download_media(&sess, &message_id, thumb_only).await {
                                        Ok(dl) => {
                                            if dl.bytes.is_empty() {
                                                send_fail(
                                                    "Server mengembalikan media kosong.".into(),
                                                );
                                                return;
                                            }
                                            // Server lama/remote yang mengabaikan
                                            // ?thumb=1 mengirim berkas video penuh;
                                            // itu bukan thumbnail dan tidak bisa
                                            // didekode sebagai gambar.
                                            if !open_after
                                                && dl
                                                    .content_type
                                                    .to_ascii_lowercase()
                                                    .starts_with("video/")
                                            {
                                                send_fail(
                                                    "Thumbnail tidak tersedia dari server; gunakan Unduh penuh untuk melihat media ini."
                                                        .into(),
                                                );
                                                return;
                                            }
                                            let safe_path = resolve_safe_media_path_kind(
                                                &media_root,
                                                is_embedded,
                                                &message_id,
                                                &dl,
                                                thumb_only && !open_after,
                                            );
                                            if open_after {
                                                match safe_path {
                                                    Ok(lp) => {
                                                        let _ = evt_tx_bg.send(
                                                            AppEvent::MediaFileReady {
                                                                message_id,
                                                                local_path: lp
                                                                    .to_string_lossy()
                                                                    .to_string(),
                                                            },
                                                        );
                                                        ctx_bg.request_repaint();
                                                    }
                                                    Err(err) => {
                                                        send_fail(format!(
                                                            "Media ditolak oleh kebijakan keamanan: {err}"
                                                        ));
                                                    }
                                                }
                                            } else {
                                                match decode_color_image_result(&dl.bytes) {
                                                    Ok(img) => {
                                                        let _ = evt_tx_bg.send(
                                                            AppEvent::MediaImageLoaded {
                                                                message_id,
                                                                image: img,
                                                                local_path: safe_path
                                                                    .ok()
                                                                    .map(|p| {
                                                                        p.to_string_lossy()
                                                                            .to_string()
                                                                    }),
                                                                thumb_only,
                                                            },
                                                        );
                                                        ctx_bg.request_repaint();
                                                    }
                                                    Err(err) => {
                                                        send_fail(err);
                                                    }
                                                }
                                            }
                                        }
                                        Err(e) => {
                                            send_fail(media_download_error(
                                                open_after, thumb_only, &e.to_string(),
                                            ));
                                        }
                                    }
                                });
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
                                // Paginasi penuh + filter 24 jam di worker
                                // sebagai pagar kedua (engine juga memfilter);
                                // kegagalan adalah StatusesLoadFailed agar UI
                                // membedakan error dari kosong beneran.
                                let acc_opt = find_account(&storage, &account_id).await;
                                match acc_opt {
                                    None => emit(AppEvent::StatusesLoadFailed(
                                        "Akun tidak ditemukan; status tidak dapat dimuat.".into(),
                                    )),
                                    Some(acc) => {
                                        match build_client_for_instance(
                                            &storage,
                                            &keyring,
                                            embedded_api_key.as_deref(),
                                            &acc.instance_id,
                                        )
                                        .await
                                        {
                                            Err(e) => emit(AppEvent::StatusesLoadFailed(format!(
                                                "Klien engine tidak tersedia; status tidak dapat dimuat: {e}"
                                            ))),
                                            Ok(client) => {
                                                let evt_tx_bg = evt_tx.clone();
                                                let ctx_bg = ctx.clone();
                                                let sess = acc.session_name.clone();
                                                tokio::spawn(async move {
                                                    let cutoff = Utc::now().timestamp() - 24 * 3600;
                                                    let mut all = Vec::new();
                                                    let mut offset = 0usize;
                                                    let mut failure: Option<String> = None;
                                                    // Maks 10 halaman x 100 = 1000 status <24 jam.
                                                    for _ in 0..10 {
                                                        match client
                                                            .list_statuses_page(&sess, 100, offset)
                                                            .await
                                                        {
                                                            Ok(page) => {
                                                                let n = page.len();
                                                                all.extend(
                                                                    page.into_iter().filter(|st| {
                                                                        st.timestamp >= cutoff
                                                                    }),
                                                                );
                                                                offset += n;
                                                                if n < 100 {
                                                                    break;
                                                                }
                                                            }
                                                            Err(e) => {
                                                                failure = Some(format!(
                                                                    "Gagal memuat status: {e}"
                                                                ));
                                                                break;
                                                            }
                                                        }
                                                    }
                                                    match failure {
                                                        Some(msg) => {
                                                            let _ = evt_tx_bg.send(
                                                                AppEvent::StatusesLoadFailed(msg),
                                                            );
                                                        }
                                                        None => {
                                                            let _ = evt_tx_bg.send(
                                                                AppEvent::StatusesLoaded(all),
                                                            );
                                                        }
                                                    }
                                                    ctx_bg.request_repaint();
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                            AppCommand::LoadChatPage { account_id, filter } => {
                                // Halaman Arsip/Channel: paginasi overview
                                // berfilter sampai habis (maks 25x200),
                                // upsert ke storage, rekonsiliasi bendera
                                // lokal yang sudah tidak ada di hasil, lalu
                                // kirim subset dari storage ke UI.
                                let acc_opt = find_account(&storage, &account_id).await;
                                let Some(acc) = acc_opt else {
                                    emit(AppEvent::ChatPageLoadFailed {
                                        filter,
                                        error: "Akun tidak ditemukan; halaman tidak dapat dimuat."
                                            .into(),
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
                                        emit(AppEvent::ChatPageLoadFailed {
                                            filter,
                                            error: format!(
                                                "Klien engine tidak tersedia; halaman tidak dapat dimuat: {e}"
                                            ),
                                        });
                                        continue;
                                    }
                                };
                                let mut keep_ids: HashSet<String> = HashSet::new();
                                let mut offset = 0usize;
                                let mut truncated = false;
                                let mut failure: Option<String> = None;
                                for page_idx in 0..25 {
                                    match client
                                        .list_chats_page(
                                            &account_id,
                                            &acc.session_name,
                                            200,
                                            offset,
                                            Some(filter.as_engine_param()),
                                        )
                                        .await
                                    {
                                        Ok(page) => {
                                            let n = page.len();
                                            for c in &page {
                                                keep_ids.insert(c.chat_id.clone());
                                                let _ = storage.upsert_chat(c).await;
                                            }
                                            offset += n;
                                            if n < 200 {
                                                break;
                                            }
                                            if page_idx == 24 {
                                                truncated = true;
                                            }
                                        }
                                        Err(e) => {
                                            failure = Some(format!(
                                                "Gagal memuat halaman dari engine: {e}"
                                            ));
                                            break;
                                        }
                                    }
                                }
                                if let Some(error) = failure {
                                    emit(AppEvent::ChatPageLoadFailed { filter, error });
                                    continue;
                                }
                                if !truncated {
                                    // Bendera lokal yang tidak ada di hasil
                                    // otoritatif berarti sudah unarchive /
                                    // leave-channel di perangkat lain.
                                    let mut stale: Vec<String> = Vec::new();
                                    let mut local_offset = 0i64;
                                    loop {
                                        match storage
                                            .list_chats_filtered(
                                                &account_id,
                                                filter,
                                                200,
                                                local_offset,
                                            )
                                            .await
                                        {
                                            Ok(page) => {
                                                let n = page.len() as i64;
                                                for c in page {
                                                    if !keep_ids.contains(&c.chat_id) {
                                                        stale.push(c.chat_id);
                                                    }
                                                }
                                                local_offset += n;
                                                if n < 200 {
                                                    break;
                                                }
                                            }
                                            Err(_) => break,
                                        }
                                    }
                                    for chat_id in stale {
                                        match filter {
                                            ChatListFilter::Archived => {
                                                let _ = storage
                                                    .set_chat_archived(&account_id, &chat_id, false)
                                                    .await;
                                            }
                                            ChatListFilter::Channels => {
                                                let _ = storage
                                                    .set_chat_channel(&account_id, &chat_id, false)
                                                    .await;
                                            }
                                            ChatListFilter::All => {}
                                        }
                                    }
                                }
                                let mut chats: Vec<Chat> = Vec::new();
                                let mut local_failed = false;
                                let mut local_offset = 0i64;
                                loop {
                                    match storage
                                        .list_chats_filtered(&account_id, filter, 200, local_offset)
                                        .await
                                    {
                                        Ok(page) => {
                                            let n = page.len() as i64;
                                            chats.extend(page);
                                            local_offset += n;
                                            if n < 200 || chats.len() >= 5000 {
                                                break;
                                            }
                                        }
                                        Err(e) => {
                                            emit(AppEvent::ChatPageLoadFailed {
                                                filter,
                                                error: format!(
                                                    "Gagal membaca cache lokal halaman: {e}"
                                                ),
                                            });
                                            chats.clear();
                                            local_failed = true;
                                            break;
                                        }
                                    }
                                }
                                if !local_failed {
                                    emit(AppEvent::ChatPageLoaded {
                                        account_id,
                                        filter,
                                        chats,
                                        truncated,
                                    });
                                }
                            }
                            AppCommand::LoadStickers {
                                account_id,
                                refresh,
                                retry_failed,
                            } => {
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::StickersFailed(
                                        "Akun tidak ditemukan; stiker tidak dapat dimuat.".into(),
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
                                        let evt_tx_bg = evt_tx.clone();
                                        let ctx_bg = ctx.clone();
                                        let sess = acc.session_name.clone();
                                        tokio::spawn(async move {
                                            run_load_stickers(
                                                client, sess, refresh, retry_failed, evt_tx_bg,
                                            )
                                            .await;
                                            ctx_bg.request_repaint();
                                        });
                                    }
                                    Err(e) => emit(AppEvent::StickersFailed(format!(
                                        "Klien engine tidak tersedia; stiker tidak dapat dimuat ({e})."
                                    ))),
                                }
                            }
                            AppCommand::SearchLocal { account_id, query } => {
                                match storage
                                    .search_messages_with_total(&account_id, &query, 50)
                                    .await
                                {
                                    Ok((results, total)) => {
                                        emit(AppEvent::SearchResults { results, total })
                                    }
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
                            AppCommand::SendTestNotification => {
                                let enabled = notify_shared
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .enabled;
                                if !enabled {
                                    emit(AppEvent::NotificationStatus(Some(
                                        "Notifikasi desktop nonaktif; aktifkan dulu untuk mengirim uji.".into(),
                                    )));
                                } else {
                                    let content = ToastContent {
                                        title: "WahaDesk — notifikasi uji".into(),
                                        body: "Ini notifikasi uji dari Pengaturan. Klik untuk membuka WahaDesk.".into(),
                                        account_id: String::new(),
                                        chat_id: String::new(),
                                    };
                                    match notifier.show(&content, &notify_wake) {
                                        Ok(()) => emit(AppEvent::NotificationStatus(None)),
                                        Err(e) => {
                                            emit(AppEvent::NotificationStatus(Some(e)))
                                        }
                                    }
                                }
                            }
                            AppCommand::LoadSecurityEvents => {
                                match storage.list_security_events(50).await {
                                    Ok(evs) => emit(AppEvent::SecurityEventsLoaded(evs)),
                                    Err(e) => emit(AppEvent::Error(format!(
                                        "Gagal memuat kejadian keamanan: {e}"
                                    ))),
                                }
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
                                // Pohon tersimpan tampil seketika; fetch live
                                // menyusul dan kegagalannya jujur (bukan
                                // halaman kosong senyap).
                                if let Ok(cached) = storage.list_communities(&account_id).await {
                                    if !cached.is_empty() {
                                        emit(AppEvent::CommunitiesLoaded(cached));
                                    }
                                }
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::CommunitiesFailed {
                                        error: "Akun tidak ditemukan.".into(),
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
                                        emit(AppEvent::CommunitiesFailed {
                                            error: format!("Klien engine tidak tersedia: {e}"),
                                        });
                                        continue;
                                    }
                                };
                                match client.list_communities(&acc.session_name).await {
                                    Ok(list) => {
                                        if let Err(e) =
                                            storage.replace_communities(&account_id, &list).await
                                        {
                                            emit(AppEvent::StatusNotice(format!(
                                                "Komunitas dimuat tetapi gagal disimpan lokal: {e}"
                                            )));
                                        }
                                        emit(AppEvent::CommunitiesLoaded(list));
                                    }
                                    Err(e) => emit(AppEvent::CommunitiesFailed {
                                        error: format!("{e}"),
                                    }),
                                }
                            }
                            AppCommand::SetChatArchived {
                                account_id,
                                chat_id,
                                archived,
                            } => {
                                if let Err(e) = storage.set_chat_archived(&account_id, &chat_id, archived).await {
                                    emit(AppEvent::Error(format!(
                                        "Gagal mengarsipkan obrolan secara lokal: {e}"
                                    )));
                                }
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
                                if let Err(e) = storage.set_chat_favorite(&account_id, &chat_id, favorite).await {
                                    emit(AppEvent::Error(format!(
                                        "Gagal mengubah favorit obrolan secara lokal: {e}"
                                    )));
                                }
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
                                if let Err(e) = storage.set_chat_muted(&account_id, &chat_id, muted_until).await {
                                    emit(AppEvent::Error(format!(
                                        "Gagal membisukan obrolan secara lokal: {e}"
                                    )));
                                }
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
                                if let Err(e) =
                                    storage.set_chat_pinned(&account_id, &chat_id, pinned).await
                                {
                                    emit(AppEvent::Error(format!(
                                        "Gagal menyematkan obrolan secara lokal: {e}"
                                    )));
                                }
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
                                if let Err(e) =
                                    storage.set_chat_locked(&account_id, &chat_id, locked).await
                                {
                                    emit(AppEvent::Error(format!(
                                        "Gagal mengubah kunci obrolan secara lokal: {e}"
                                    )));
                                }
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
                                    if let Ok(Some(msg)) =
                                        storage.get_message(&account_id, mid).await
                                    {
                                        if let Err(e) = crate::message_ops::can_revoke(&msg, chat_id.ends_with("@g.us")) {
                                            last_err = Some(e);
                                            continue;
                                        }
                                    }
                                    match client
                                        .delete_message_for_everyone(
                                            &acc.session_name,
                                            &chat_id,
                                            mid,
                                        )
                                        .await
                                    {
                                        Ok(()) => {
                                            // Pertahankan bubble "Pesan ini dihapus".
                                            let _ = storage
                                                .apply_message_revoke(&account_id, mid)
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
                            AppCommand::EditMessage {
                                account_id,
                                chat_id,
                                message_id,
                                text,
                            } => {
                                let text = match crate::message_ops::validate_edit_text(&text) {
                                    Ok(t) => t,
                                    Err(e) => {
                                        emit(AppEvent::Error(e));
                                        continue;
                                    }
                                };
                                match storage.get_message(&account_id, &message_id).await {
                                    Ok(Some(msg)) => {
                                        if let Err(e) = crate::message_ops::can_edit(
                                            &msg,
                                            Utc::now().timestamp(),
                                        ) {
                                            emit(AppEvent::Error(e));
                                            continue;
                                        }
                                    }
                                    _ => {
                                        emit(AppEvent::Error(
                                            "Pesan tidak ditemukan di penyimpanan lokal; edit dibatalkan.".into(),
                                        ));
                                        continue;
                                    }
                                }
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::Error("Gagal edit: akun tidak ditemukan.".into()));
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage, &keyring, embedded_api_key.as_deref(), &acc.instance_id,
                                ).await {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::Error(format!("Gagal edit: client tidak tersedia ({e}).")));
                                        continue;
                                    }
                                };
                                match client.edit_message(&acc.session_name, &chat_id, &message_id, &text).await {
                                    Ok(()) => {
                                        let _ = storage.apply_message_edit(&account_id, &message_id, &text).await;
                                        if let Ok(fresh) = storage.list_messages(&account_id, &chat_id, 50, 0).await {
                                            emit(AppEvent::MessagesLoaded { account_id, chat_id, messages: fresh, from_cache: false });
                                        }
                                        emit(AppEvent::StatusNotice("Pesan diedit.".into()));
                                    }
                                    Err(e) => emit(AppEvent::Error(format!("Gagal mengedit pesan: {e}"))),
                                }
                            }
                            AppCommand::DeleteMessagesForMe {
                                account_id,
                                chat_id,
                                message_ids,
                            } => {
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::Error("Gagal hapus untuk saya: akun tidak ditemukan.".into()));
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage, &keyring, embedded_api_key.as_deref(), &acc.instance_id,
                                ).await {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::Error(format!("Gagal hapus untuk saya: client tidak tersedia ({e}).")));
                                        continue;
                                    }
                                };
                                let remote = acc.instance_id != EMBEDDED_INSTANCE_ID;
                                let mut done = 0usize;
                                let mut last_err: Option<String> = None;
                                for mid in &message_ids {
                                    match client.delete_message_for_me(&acc.session_name, &chat_id, mid, remote).await {
                                        Ok(()) => {
                                            let _ = storage.hide_messages_local(&account_id, std::slice::from_ref(mid)).await;
                                            done += 1;
                                        }
                                        Err(e) => last_err = Some(e.to_string()),
                                    }
                                }
                                if let Ok(fresh) = storage.list_messages(&account_id, &chat_id, 50, 0).await {
                                    emit(AppEvent::MessagesLoaded { account_id, chat_id, messages: fresh, from_cache: false });
                                }
                                if done > 0 {
                                    emit(AppEvent::StatusNotice(format!(
                                        "{done} pesan dihapus untuk Anda di sini; permintaan hapus untuk saya terkirim, sinkron ke perangkat lain tidak terjamin seketika."
                                    )));
                                }
                                if let Some(e) = last_err {
                                    emit(AppEvent::Error(format!("Hapus untuk saya gagal: {e}")));
                                }
                            }
                            AppCommand::ForwardMessage {
                                account_id,
                                source_chat_id,
                                dest_chat_id,
                                message_id,
                            } => {
                                let from_me = match storage.get_message(&account_id, &message_id).await {
                                    Ok(Some(msg)) => {
                                        if msg.is_revoked {
                                            emit(AppEvent::Error("Pesan yang sudah dihapus tidak bisa diteruskan.".into()));
                                            continue;
                                        }
                                        msg.direction == MessageDirection::Outbound
                                    }
                                    _ => {
                                        emit(AppEvent::Error("Pesan asal tidak ditemukan; teruskan dibatalkan.".into()));
                                        continue;
                                    }
                                };
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::Error("Gagal meneruskan: akun tidak ditemukan.".into()));
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage, &keyring, embedded_api_key.as_deref(), &acc.instance_id,
                                ).await {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::Error(format!("Gagal meneruskan: client tidak tersedia ({e}).")));
                                        continue;
                                    }
                                };
                                let remote = acc.instance_id != EMBEDDED_INSTANCE_ID;
                                match client.forward_message(&acc.session_name, &dest_chat_id, &source_chat_id, &message_id, from_me, remote).await {
                                    Ok(_) => emit(AppEvent::StatusNotice("Pesan diteruskan.".into())),
                                    Err(e) => emit(AppEvent::Error(format!(
                                        "Gagal meneruskan pesan secara asli: {e}"
                                    ))),
                                }
                            }
                            AppCommand::PinMessage {
                                account_id,
                                chat_id,
                                message_id,
                                duration_secs,
                            } => {
                                if let Some(d) = duration_secs {
                                    if let Err(e) = crate::message_ops::validate_pin_duration(d) {
                                        emit(AppEvent::Error(e));
                                        continue;
                                    }
                                    let now = Utc::now().timestamp();
                                    let already = storage.get_message(&account_id, &message_id).await
                                        .ok().flatten()
                                        .and_then(|m| m.pinned_until)
                                        .map(|t| t > now).unwrap_or(false);
                                    if !already {
                                        if let Ok(n) = storage.count_pinned_messages(&account_id, &chat_id, now).await {
                                            if n >= crate::message_ops::MAX_PINNED_PER_CHAT {
                                                emit(AppEvent::Error("Maksimal 3 pesan tersemat per chat. Lepas semat salah satu dulu.".into()));
                                                continue;
                                            }
                                        }
                                    }
                                }
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::Error("Gagal menyematkan: akun tidak ditemukan.".into()));
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage, &keyring, embedded_api_key.as_deref(), &acc.instance_id,
                                ).await {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::Error(format!("Gagal menyematkan: client tidak tersedia ({e}).")));
                                        continue;
                                    }
                                };
                                match client.pin_message(&acc.session_name, &chat_id, &message_id, duration_secs).await {
                                    Ok(()) => {
                                        let until = duration_secs.map(|d| Utc::now().timestamp() + d);
                                        let _ = storage.set_message_pinned(&account_id, &message_id, until).await;
                                        if let Ok(fresh) = storage.list_messages(&account_id, &chat_id, 50, 0).await {
                                            emit(AppEvent::MessagesLoaded { account_id, chat_id, messages: fresh, from_cache: false });
                                        }
                                        emit(AppEvent::StatusNotice(if until.is_some() {
                                            "Pesan disematkan di chat.".into()
                                        } else {
                                            "Semat pesan dilepas.".into()
                                        }));
                                    }
                                    Err(e) => emit(AppEvent::Error(format!("Gagal menyematkan pesan: {e}"))),
                                }
                            }
                            AppCommand::SendPoll {
                                account_id,
                                chat_id,
                                name,
                                options,
                                multiple,
                            } => {
                                let (name, options, selectable) = match crate::message_ops::validate_poll(&name, &options, multiple) {
                                    Ok(v) => v,
                                    Err(e) => { emit(AppEvent::Error(e)); continue; }
                                };
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::Error("Gagal kirim polling: akun tidak ditemukan.".into()));
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage, &keyring, embedded_api_key.as_deref(), &acc.instance_id,
                                ).await {
                                    Ok(c) => c,
                                    Err(e) => { emit(AppEvent::Error(format!("Gagal kirim polling: {e}"))); continue; }
                                };
                                let remote = acc.instance_id != EMBEDDED_INSTANCE_ID;
                                match client.send_poll(&acc.session_name, &chat_id, &name, &options, multiple, remote).await {
                                    Ok(sent_id) => {
                                        let kind = if selectable == 0 { "Pilih beberapa" } else { "Pilih satu" };
                                        let mut body = format!("[Polling] {name}\n{kind}");
                                        for o in &options { body.push_str(&format!("\n• {o}")); }
                                        let msg = Message {
                                            account_id: account_id.clone(),
                                            message_id: sent_id.unwrap_or_else(|| format!("local-{}", Uuid::new_v4())),
                                            chat_id: chat_id.clone(),
                                            direction: MessageDirection::Outbound,
                                            msg_type: "poll".into(),
                                            body,
                                            ack: 1,
                                            timestamp: Utc::now().timestamp(),
                                            ..Default::default()
                                        };
                                        let _ = storage.upsert_message(&msg).await;
                                        if let Ok(fresh) = storage.list_messages(&account_id, &chat_id, 50, 0).await {
                                            emit(AppEvent::MessagesLoaded { account_id, chat_id, messages: fresh, from_cache: false });
                                        }
                                        emit(AppEvent::StatusNotice("Polling terkirim.".into()));
                                    }
                                    Err(e) => emit(AppEvent::Error(format!("Gagal mengirim polling: {e}"))),
                                }
                            }
                            AppCommand::SendLocation {
                                account_id,
                                chat_id,
                                latitude,
                                longitude,
                                name,
                                address,
                            } => {
                                if let Err(e) = crate::message_ops::validate_location(latitude, longitude) {
                                    emit(AppEvent::Error(e));
                                    continue;
                                }
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::Error("Gagal kirim lokasi: akun tidak ditemukan.".into()));
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage, &keyring, embedded_api_key.as_deref(), &acc.instance_id,
                                ).await {
                                    Ok(c) => c,
                                    Err(e) => { emit(AppEvent::Error(format!("Gagal kirim lokasi: {e}"))); continue; }
                                };
                                let remote = acc.instance_id != EMBEDDED_INSTANCE_ID;
                                match client.send_location(&acc.session_name, &chat_id, latitude, longitude, &name, &address, remote).await {
                                    Ok(sent_id) => {
                                        let coords = format!("{latitude:.6}, {longitude:.6}");
                                        let body = if name.trim().is_empty() {
                                            format!("[Lokasi] {coords}")
                                        } else {
                                            format!("[Lokasi] {}\n{coords}", name.trim())
                                        };
                                        let msg = Message {
                                            account_id: account_id.clone(),
                                            message_id: sent_id.unwrap_or_else(|| format!("local-{}", Uuid::new_v4())),
                                            chat_id: chat_id.clone(),
                                            direction: MessageDirection::Outbound,
                                            msg_type: "location".into(),
                                            body,
                                            ack: 1,
                                            timestamp: Utc::now().timestamp(),
                                            ..Default::default()
                                        };
                                        let _ = storage.upsert_message(&msg).await;
                                        if let Ok(fresh) = storage.list_messages(&account_id, &chat_id, 50, 0).await {
                                            emit(AppEvent::MessagesLoaded { account_id, chat_id, messages: fresh, from_cache: false });
                                        }
                                        emit(AppEvent::StatusNotice("Lokasi terkirim.".into()));
                                    }
                                    Err(e) => emit(AppEvent::Error(format!("Gagal mengirim lokasi: {e}"))),
                                }
                            }
                            AppCommand::SendContact {
                                account_id,
                                chat_id,
                                name,
                                phone,
                            } => {
                                let (name, digits) = match crate::message_ops::validate_contact(&name, &phone) {
                                    Ok(v) => v,
                                    Err(e) => { emit(AppEvent::Error(e)); continue; }
                                };
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::Error("Gagal kirim kontak: akun tidak ditemukan.".into()));
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage, &keyring, embedded_api_key.as_deref(), &acc.instance_id,
                                ).await {
                                    Ok(c) => c,
                                    Err(e) => { emit(AppEvent::Error(format!("Gagal kirim kontak: {e}"))); continue; }
                                };
                                let remote = acc.instance_id != EMBEDDED_INSTANCE_ID;
                                match client.send_contact_vcard(&acc.session_name, &chat_id, &name, &digits, remote).await {
                                    Ok(sent_id) => {
                                        let vcard = format!("BEGIN:VCARD\nVERSION:3.0\nFN:{name}\nTEL;type=CELL;waid={digits}:+{digits}\nEND:VCARD");
                                        let msg = Message {
                                            account_id: account_id.clone(),
                                            message_id: sent_id.unwrap_or_else(|| format!("local-{}", Uuid::new_v4())),
                                            chat_id: chat_id.clone(),
                                            direction: MessageDirection::Outbound,
                                            msg_type: "contact".into(),
                                            body: format!("[Kontak] {name}\n+{digits}\n{vcard}"),
                                            ack: 1,
                                            timestamp: Utc::now().timestamp(),
                                            ..Default::default()
                                        };
                                        let _ = storage.upsert_message(&msg).await;
                                        if let Ok(fresh) = storage.list_messages(&account_id, &chat_id, 50, 0).await {
                                            emit(AppEvent::MessagesLoaded { account_id, chat_id, messages: fresh, from_cache: false });
                                        }
                                        emit(AppEvent::StatusNotice("Kontak terkirim.".into()));
                                    }
                                    Err(e) => emit(AppEvent::Error(format!("Gagal mengirim kontak: {e}"))),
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

                            AppCommand::SetContactBlocked { account_id, chat_id, blocked } => {
                                match account_client(&storage, &keyring, embedded_api_key.as_deref(), &account_id).await {
                                    Ok((acc, client)) => match client.set_contact_blocked(&acc.session_name, &chat_id, blocked).await {
                                        Ok(list) => {
                                            let _ = storage.replace_blocked_contacts(&account_id, &list).await;
                                            emit(AppEvent::ContactBlockChanged { chat_id, blocked });
                                            emit(AppEvent::BlockedContactsLoaded { account_id, contacts: list });
                                            emit(AppEvent::StatusNotice(if blocked { "Kontak diblokir.".into() } else { "Blokir kontak dibuka.".into() }));
                                        }
                                        Err(e) => emit(AppEvent::Error(format!("Gagal {} kontak: {e}", if blocked { "memblokir" } else { "membuka blokir" }))),
                                    },
                                    Err(e) => emit(AppEvent::Error(e)),
                                }
                            }
                            AppCommand::LoadBlockedContacts { account_id } => {
                                if let Ok(cached) = storage.list_blocked_contacts(&account_id).await {
                                    if !cached.is_empty() {
                                        emit(AppEvent::BlockedContactsLoaded { account_id: account_id.clone(), contacts: cached });
                                    }
                                }
                                match account_client(&storage, &keyring, embedded_api_key.as_deref(), &account_id).await {
                                    Ok((acc, client)) => match client.list_blocked_contacts(&acc.session_name).await {
                                        Ok(list) => {
                                            let _ = storage.replace_blocked_contacts(&account_id, &list).await;
                                            emit(AppEvent::BlockedContactsLoaded { account_id, contacts: list });
                                        }
                                        Err(e) => emit(AppEvent::StatusNotice(format!("Daftar terblokir tidak dapat dimuat dari engine: {e}"))),
                                    },
                                    Err(e) => emit(AppEvent::StatusNotice(e)),
                                }
                            }
                            AppCommand::CreateGroup { account_id, name, participants, description, community_jid } => {
                                match account_client(&storage, &keyring, embedded_api_key.as_deref(), &account_id).await {
                                    Ok((acc, client)) => match client.create_group(&acc.session_name, &name, &participants, &description, community_jid.as_deref()).await {
                                        Ok(meta) => emit(AppEvent::GroupCreated { account_id, meta, kind: "group".into() }),
                                        Err(e) => emit(AppEvent::CreateFailed { error: format!("Gagal membuat grup: {e}") }),
                                    },
                                    Err(e) => emit(AppEvent::CreateFailed { error: e }),
                                }
                            }
                            AppCommand::CreateCommunity { account_id, name, description } => {
                                match account_client(&storage, &keyring, embedded_api_key.as_deref(), &account_id).await {
                                    Ok((acc, client)) => match client.create_community(&acc.session_name, &name, &description).await {
                                        Ok(meta) => emit(AppEvent::GroupCreated { account_id, meta, kind: "community".into() }),
                                        Err(e) => emit(AppEvent::CreateFailed { error: format!("Gagal membuat komunitas: {e}") }),
                                    },
                                    Err(e) => emit(AppEvent::CreateFailed { error: e }),
                                }
                            }
                            AppCommand::CreateChannel { account_id, name, description } => {
                                match account_client(&storage, &keyring, embedded_api_key.as_deref(), &account_id).await {
                                    Ok((acc, client)) => match client.create_channel(&acc.session_name, &name, &description).await {
                                        Ok(channel) => emit(AppEvent::ChannelCreated { account_id, channel }),
                                        Err(e) => emit(AppEvent::CreateFailed { error: format!("Gagal membuat saluran: {e}") }),
                                    },
                                    Err(e) => emit(AppEvent::CreateFailed { error: e }),
                                }
                            }
                            AppCommand::PreviewGroupInvite { account_id, code } => {
                                match account_client(&storage, &keyring, embedded_api_key.as_deref(), &account_id).await {
                                    Ok((acc, client)) => match client.group_invite_info(&acc.session_name, &code).await {
                                        Ok(meta) => emit(AppEvent::GroupInvitePreview { meta }),
                                        Err(e) => emit(AppEvent::CreateFailed { error: format!("Tautan undangan tidak dapat dibaca: {e}") }),
                                    },
                                    Err(e) => emit(AppEvent::CreateFailed { error: e }),
                                }
                            }
                            AppCommand::JoinGroup { account_id, code } => {
                                match account_client(&storage, &keyring, embedded_api_key.as_deref(), &account_id).await {
                                    Ok((acc, client)) => match client.join_group_with_link(&acc.session_name, &code).await {
                                        Ok(meta) => emit(AppEvent::GroupCreated { account_id, meta, kind: "join".into() }),
                                        Err(e) => emit(AppEvent::CreateFailed { error: format!("Gagal bergabung ke grup: {e}") }),
                                    },
                                    Err(e) => emit(AppEvent::CreateFailed { error: e }),
                                }
                            }
                            AppCommand::UpdateGroupParticipants { account_id, group_jid, action, participants } => {
                                match account_client(&storage, &keyring, embedded_api_key.as_deref(), &account_id).await {
                                    Ok((acc, client)) => match client.update_group_participants(&acc.session_name, &group_jid, &action, &participants).await {
                                        Ok(()) => {
                                            emit(AppEvent::StatusNotice(match action.as_str() {
                                                "add" => "Anggota ditambahkan.".into(),
                                                "remove" => "Anggota dikeluarkan.".into(),
                                                "promote" => "Anggota dijadikan admin.".into(),
                                                "demote" => "Admin diturunkan.".into(),
                                                _ => "Anggota diperbarui.".into(),
                                            }));
                                            if let Ok(meta) = client.get_group_info(&acc.session_name, &group_jid).await {
                                                emit(AppEvent::GroupInfoLoaded(meta));
                                            }
                                        }
                                        Err(e) => emit(AppEvent::Error(format!("Gagal mengubah anggota grup: {e}"))),
                                    },
                                    Err(e) => emit(AppEvent::Error(e)),
                                }
                            }
                            AppCommand::UpdateGroupSettings { account_id, group_jid, settings } => {
                                match account_client(&storage, &keyring, embedded_api_key.as_deref(), &account_id).await {
                                    Ok((acc, client)) => match client.update_group_settings(&acc.session_name, &group_jid, &settings).await {
                                        Ok(meta) => {
                                            emit(AppEvent::GroupInfoLoaded(meta));
                                            emit(AppEvent::StatusNotice("Pengaturan grup disimpan.".into()));
                                        }
                                        Err(e) => emit(AppEvent::Error(format!("Gagal menyimpan pengaturan grup: {e}"))),
                                    },
                                    Err(e) => emit(AppEvent::Error(e)),
                                }
                            }
                            AppCommand::FetchGroupInviteLink { account_id, group_jid, reset } => {
                                match account_client(&storage, &keyring, embedded_api_key.as_deref(), &account_id).await {
                                    Ok((acc, client)) => match client.group_invite_link(&acc.session_name, &group_jid, reset).await {
                                        Ok(link) => emit(AppEvent::GroupInviteLinkLoaded { group_jid, link }),
                                        Err(e) => emit(AppEvent::Error(format!("Gagal mengambil tautan undangan: {e}"))),
                                    },
                                    Err(e) => emit(AppEvent::Error(e)),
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
                                if let Err(e) =
                                    wahadesk_assistant::validate_provider_url(&config.base_url)
                                {
                                    emit(AppEvent::Error(format!(
                                        "Konfigurasi provider tidak disimpan: {e}"
                                    )));
                                    continue;
                                }
                                if config.model.trim().is_empty() {
                                    emit(AppEvent::Error(
                                        "Konfigurasi provider tidak disimpan: nama model kosong."
                                            .into(),
                                    ));
                                    continue;
                                }
                                let key_supplied = api_key_opt
                                    .as_deref()
                                    .map(|s| !s.trim().is_empty())
                                    .unwrap_or(false);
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
                                    // Belum teruji sampai tes koneksi berhasil;
                                    // jangan klaim dukungan tool lebih dulu.
                                    supports_tools: false,
                                    consented_at: Some(Utc::now().timestamp()),
                                    created_at: Utc::now().timestamp(),
                                };
                                match storage.upsert_ai_provider(&rec).await {
                                    Ok(()) => {
                                        emit(AppEvent::StatusNotice(
                                            "Penyedia Asisten AI tersimpan aman (API key di Windows Credential Manager)."
                                                .into(),
                                        ));
                                        let mut saved_cfg = config.clone();
                                        saved_cfg.consented_at = rec.consented_at;
                                        let has_saved_key = key_supplied
                                            || wahadesk_assistant::load_provider_api_key(
                                                &config.secret_ref,
                                            )
                                            .map(|s| !s.is_empty())
                                            .unwrap_or(false);
                                        emit(AppEvent::AssistantProviderLoaded {
                                            config: Some(saved_cfg),
                                            has_saved_key,
                                        });
                                    }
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
                                match storage.list_ai_audit(&account_id, 100).await {
                                    Ok(rows) => emit(AppEvent::AssistantAuditLoaded(rows)),
                                    Err(e) => emit(AppEvent::Error(format!(
                                        "Gagal memuat log audit asisten: {e}"
                                    ))),
                                }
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
                            AppCommand::LoadAssistantProvider => {
                                let (config, has_saved_key) =
                                    load_saved_assistant_provider(&storage).await;
                                emit(AppEvent::AssistantProviderLoaded {
                                    config,
                                    has_saved_key,
                                });
                            }
                            AppCommand::ClearAssistantProviderApiKey { secret_ref } => {
                                match wahadesk_assistant::delete_provider_api_key(&secret_ref) {
                                    Ok(()) => {
                                        emit(AppEvent::StatusNotice(
                                            "API key provider dihapus dari Windows Credential Manager."
                                                .into(),
                                        ));
                                        let (config, has_saved_key) =
                                            load_saved_assistant_provider(&storage).await;
                                        emit(AppEvent::AssistantProviderLoaded {
                                            config,
                                            has_saved_key,
                                        });
                                    }
                                    Err(e) => emit(AppEvent::Error(format!(
                                        "Gagal menghapus API key provider: {e}"
                                    ))),
                                }
                            }
                            AppCommand::SummarizeChatWithProvider {
                                account_id,
                                session_id,
                                prompt,
                                scope,
                                chat_id,
                                redact,
                            } => {
                                let storage_bg = storage.clone();
                                let evt_bg = evt_tx.clone();
                                let ctx_bg = ctx.clone();
                                tokio::spawn(async move {
                                    let outcome = summarize_chat_via_provider(
                                        &storage_bg,
                                        &account_id,
                                        &session_id,
                                        &prompt,
                                        scope,
                                        chat_id.as_deref(),
                                        redact,
                                    )
                                    .await;
                                    let _ = evt_bg.send(AppEvent::AssistantSummaryReady {
                                        session_id,
                                        outcome,
                                    });
                                    ctx_bg.request_repaint();
                                });
                            }
                            AppCommand::LoadCalls { account_id } => {
                                match storage.list_calls(&account_id, 100).await {
                                    Ok(rows) => emit(AppEvent::CallsLoaded(rows)),
                                    Err(e) => emit(AppEvent::CallsLoadFailed(format!(
                                        "Gagal memuat riwayat panggilan: {e}"
                                    ))),
                                }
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

    WorkerHandle {
        cmd_tx,
        evt_rx,
        notify_click_rx,
    }
}

/// Loads the whole sticker library progressively: every engine page,
/// then parallel download/decode batches. No 40 cap, no silent failure.
async fn run_load_stickers(
    client: WahaClient,
    session: String,
    refresh: bool,
    retry_failed: bool,
    evt_tx: std_mpsc::Sender<AppEvent>,
) {
    let mut note: Option<String> = None;
    if refresh {
        match client.refresh_stickers(&session).await {
            Ok(report) => {
                note = Some(format!(
                    "Sinkronisasi stiker berjalan di latar ({}); menampilkan cache saat ini, drawer diperbarui otomatis saat selesai.",
                    report.status
                ));
            }
            Err(e) => {
                note = Some(format!(
                    "Gagal memulai sinkronisasi stiker: {e}. Menampilkan cache yang ada."
                ));
            }
        }
    }
    let page = match client.list_all_stickers(&session).await {
        Ok(page) => page,
        Err(e) => {
            let _ = evt_tx.send(AppEvent::StickersFailed(format!(
                "Gagal memuat daftar stiker: {e}"
            )));
            return;
        }
    };
    if !refresh && retry_failed && (page.counts.failed > 0 || page.counts.pending > 0) {
        if client.refresh_stickers(&session).await.is_ok() {
            note = Some(format!(
                "{} stiker belum terunduh; percobaan ulang berjalan di latar.",
                page.counts.failed + page.counts.pending
            ));
        }
    }
    let total = page.items.len();
    let counts = page.counts.clone();
    let packs = page.packs.clone();
    if total == 0 {
        let _ = evt_tx.send(AppEvent::StickersLoaded {
            items: Vec::new(),
            packs,
            counts,
            total: 0,
            append: false,
            done: true,
            error: note,
        });
        return;
    }
    const BATCH: usize = 48;
    const PARALLEL: usize = 8;
    let chunks: Vec<Vec<StickerDto>> = page
        .items
        .chunks(BATCH)
        .map(|chunk| chunk.to_vec())
        .collect();
    let chunk_count = chunks.len();
    for (chunk_idx, chunk) in chunks.into_iter().enumerate() {
        let mut loaded: Vec<LoadedSticker> = Vec::with_capacity(chunk.len());
        let mut pending: Vec<StickerDto> = Vec::new();
        for meta in chunk {
            if meta.is_ready() {
                pending.push(meta);
            } else {
                loaded.push(LoadedSticker { meta, image: None });
            }
        }
        let mut results: Vec<(usize, LoadedSticker)> = Vec::new();
        let mut iter = pending.into_iter().enumerate().peekable();
        while iter.peek().is_some() {
            let mut join_set = tokio::task::JoinSet::new();
            for (idx, meta) in iter.by_ref().take(PARALLEL) {
                let client = client.clone();
                join_set.spawn(async move {
                    let mut meta = meta;
                    let image = match client.download_sticker(&meta.sha256).await {
                        Ok(bytes) => match decode_color_image(&bytes) {
                            Some(img) => Some(img),
                            None => {
                                meta.state = "failed".to_string();
                                meta.error =
                                    Some("File stiker tidak dapat didekode sebagai gambar.".into());
                                None
                            }
                        },
                        Err(e) => {
                            meta.state = "failed".to_string();
                            meta.error =
                                Some(format!("Gagal mengunduh stiker dari cache engine: {e}"));
                            None
                        }
                    };
                    (idx, LoadedSticker { meta, image })
                });
            }
            while let Some(joined) = join_set.join_next().await {
                if let Ok(pair) = joined {
                    results.push(pair);
                }
            }
        }
        results.sort_by_key(|(idx, _)| *idx);
        loaded.extend(results.into_iter().map(|(_, item)| item));
        let _ = evt_tx.send(AppEvent::StickersLoaded {
            items: loaded,
            packs: if chunk_idx == 0 {
                packs.clone()
            } else {
                Vec::new()
            },
            counts: counts.clone(),
            total,
            append: chunk_idx > 0,
            done: chunk_idx + 1 == chunk_count,
            error: if chunk_idx == 0 { note.clone() } else { None },
        });
    }
}

fn decode_color_image(bytes: &[u8]) -> Option<egui::ColorImage> {
    decode_color_image_result(bytes).ok()
}

fn decode_color_image_result(bytes: &[u8]) -> Result<egui::ColorImage, String> {
    // Dimensi dicek sebelum decode penuh (batas bom dekompresi 16 MP).
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("Pratinjau tidak dapat dibaca: {e}"))?;
    let (w, h) = reader.into_dimensions().map_err(|_| {
        "Thumbnail tidak tersedia atau format pratinjau tidak didukung.".to_string()
    })?;
    if (w as u64) * (h as u64) > 16_000_000 {
        return Err("Pratinjau melebihi batas 16 megapiksel.".to_string());
    }
    let dyn_img = image::load_from_memory(bytes).map_err(|_| {
        "Thumbnail tidak tersedia atau format pratinjau tidak didukung.".to_string()
    })?;
    let resized = if w > 384 || h > 384 {
        dyn_img.thumbnail(384, 384)
    } else {
        dyn_img
    };
    let rgba = resized.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        size,
        rgba.as_raw(),
    ))
}

/// Pesan kegagalan unduh yang bisa ditindaklanjuti. Media lama di server
/// WhatsApp bisa kedaluwarsa; thumbnail yang sudah tampil tidak hilang.
fn media_download_error(open_after: bool, thumb_only: bool, raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let expired = lower.contains("404")
        || lower.contains("403")
        || lower.contains("410")
        || lower.contains("expired")
        || lower.contains("kedaluwarsa")
        || lower.contains("not found")
        || lower.contains("tidak ditemukan");
    if expired && open_after {
        "Media penuh tidak dapat diunduh; media lama mungkin sudah kedaluwarsa di server WhatsApp. Minta pengirim mengirim ulang. Thumbnail tetap ditampilkan.".to_string()
    } else if expired && thumb_only {
        "Thumbnail tidak tersedia untuk media ini. Ketuk Coba lagi atau Unduh penuh.".to_string()
    } else if open_after {
        format!("Gagal mengunduh media penuh: {raw}")
    } else {
        format!("Gagal memuat pratinjau: {raw}")
    }
}

pub(crate) fn normalize_chat_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.contains('@') {
        if let Some(jid) = canonical_user_jid(trimmed) {
            return jid;
        }
        // Grup/saluran/broadcast: pertahankan, buang suffix device.
        if let Some((user, server)) = trimmed.rsplit_once('@') {
            let server = server.trim().to_ascii_lowercase();
            let user = user.trim().split(':').next().unwrap_or("").trim();
            if matches!(server.as_str(), "g.us" | "newsletter" | "broadcast")
                && !user.is_empty()
                && user
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            {
                return format!("{user}@{server}");
            }
        }
        return String::new();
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

    // WAHA resmi hanya mendokumentasikan auth WS via query x-api-key;
    // engine tertanam menerima header.
    let auth_mode = if instance_id == EMBEDDED_INSTANCE_ID {
        auth_mode
    } else {
        WsAuthMode::QueryParam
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

/// Toast desktop untuk pesan live baru (bukan edit/revoke/riwayat):
/// keputusan murni di `notify::decide`; kegagalan toast dilaporkan ke
/// UI sekali saja sampai berhasil lagi, tidak senyap dan tidak spam.
#[allow(clippy::too_many_arguments)]
async fn maybe_notify_incoming<F>(
    storage: &Storage,
    account_id: &str,
    msg: &Message,
    now_ts: i64,
    emit: &F,
    notify_shared: &SharedNotifyState,
    notifier: &mut DesktopNotifier,
    notify_wake: &std::sync::Arc<dyn Fn() + Send + Sync>,
) where
    F: Fn(AppEvent),
{
    if msg.direction != MessageDirection::Inbound
        || !notifier.mark_seen(account_id, &msg.message_id)
    {
        return;
    }
    let chat = storage
        .get_chat(account_id, &msg.chat_id)
        .await
        .ok()
        .flatten();
    let decision = {
        let shared = notify_shared.lock().unwrap_or_else(|e| e.into_inner());
        decide(
            &shared,
            &IncomingNotifyInput {
                account_id,
                chat_id: &msg.chat_id,
                chat_name: chat.as_ref().map(|c| c.name.as_str()),
                sender_name: msg.sender_name.as_deref(),
                body: &msg.body,
                msg_type: &msg.msg_type,
                is_inbound: true,
                muted_until: chat.as_ref().and_then(|c| c.muted_until),
                chat_is_locked: chat.as_ref().map(|c| c.is_locked).unwrap_or(false),
                message_ts: msg.timestamp,
                now_ts,
            },
        )
    };
    if let NotifyDecision::Show(content) = decision {
        match notifier.show(&content, notify_wake) {
            Ok(()) => emit(AppEvent::NotificationStatus(None)),
            Err(e) => {
                if notifier.take_failure_report() {
                    emit(AppEvent::NotificationStatus(Some(e)));
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_waha_ws_event<F>(
    storage: &Storage,
    instance_id: &str,
    env: WsEnvelopeDto,
    active_chat: Option<(&str, &str)>,
    emit: &F,
    notify_shared: &SharedNotifyState,
    notifier: &mut DesktopNotifier,
    notify_wake: &std::sync::Arc<dyn Fn() + Send + Sync>,
) where
    F: Fn(AppEvent),
{
    let session = env.session.as_deref().unwrap_or("default");
    let account_id = format!("{instance_id}:{session}");
    let event_id = env.dedupe_event_id();
    let now_ts = Utc::now().timestamp();

    // Status live dari backend mana pun tidak boleh jadi chat semu
    // status@broadcast di daftar chat (issue 3); halaman Status saja
    // yang dimuat ulang.
    if matches!(env.event.as_str(), "message" | "message.any") {
        let from = env.payload.get("from").and_then(|v| v.as_str());
        let to = env.payload.get("to").and_then(|v| v.as_str());
        if from == Some("status@broadcast") || to == Some("status@broadcast") {
            emit(AppEvent::StatusPageStale { account_id });
            return;
        }
    }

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
                        maybe_notify_incoming(
                            storage,
                            &account_id,
                            &msg,
                            now_ts,
                            emit,
                            notify_shared,
                            notifier,
                            notify_wake,
                        )
                        .await;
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
            // payload.id = id AKSI, editedMessageId = id asli (jangan
            // parse sebagai MessageDto: itu membuat bubble hantu).
            if let Some(ev) = crate::message_ops::parse_edited_payload(&env.payload) {
                let dedupe = format!("message.edited:{}", ev.action_id);
                if matches!(storage.mark_event_seen(&account_id, &dedupe, now_ts).await, Ok(true))
                    && matches!(
                        storage
                            .apply_message_edit(&account_id, &ev.edited_message_id, &ev.body)
                            .await,
                        Ok(true)
                    )
                {
                    if let Ok(Some(msg)) =
                        storage.get_message(&account_id, &ev.edited_message_id).await
                    {
                        emit(AppEvent::IncomingMessage {
                            account_id,
                            chat_id: msg.chat_id.clone(),
                            message: msg,
                        });
                    }
                }
            }
        }
        "message.revoked" => {
            // revokedMessageId = id asli, after.id = id aksi.
            if let Some(ev) = crate::message_ops::parse_revoked_payload(&env.payload) {
                let dedupe = format!("message.revoked:{}", ev.action_id);
                if matches!(storage.mark_event_seen(&account_id, &dedupe, now_ts).await, Ok(true))
                    && matches!(
                        storage
                            .apply_message_revoke(&account_id, &ev.revoked_message_id)
                            .await,
                        Ok(true)
                    )
                {
                    if let Ok(Some(msg)) =
                        storage.get_message(&account_id, &ev.revoked_message_id).await
                    {
                        emit(AppEvent::IncomingMessage {
                            account_id,
                            chat_id: msg.chat_id.clone(),
                            message: msg,
                        });
                    }
                }
            }
        }
        "message.pinned" => {
            if let Some(ev) = crate::message_ops::parse_pinned_payload(&env.payload) {
                let dedupe = format!("message.pinned:{}:{:?}", ev.action_id, ev.pinned_until);
                if matches!(storage.mark_event_seen(&account_id, &dedupe, now_ts).await, Ok(true))
                    && matches!(
                        storage
                            .set_message_pinned(&account_id, &ev.message_id, ev.pinned_until)
                            .await,
                        Ok(true)
                    )
                {
                    if let Ok(Some(msg)) = storage.get_message(&account_id, &ev.message_id).await
                    {
                        emit(AppEvent::IncomingMessage {
                            account_id,
                            chat_id: msg.chat_id.clone(),
                            message: msg,
                        });
                    }
                }
            }
        }
        "message.delete_for_me" => {
            // Hapus-untuk-saya dari perangkat lain (app-state embedded):
            // sembunyikan lokal persisten, bukan revoke.
            let mid = env
                .payload
                .get("messageId")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let chat_id = env
                .payload
                .get("chatId")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if !mid.is_empty() {
                let dedupe = format!("message.delete_for_me:{mid}");
                if matches!(storage.mark_event_seen(&account_id, &dedupe, now_ts).await, Ok(true))
                {
                    let _ = storage.hide_messages_local(&account_id, &[mid]).await;
                    if !chat_id.is_empty() {
                        if let Ok(fresh) = storage.list_messages(&account_id, &chat_id, 50, 0).await
                        {
                            emit(AppEvent::MessagesLoaded {
                                account_id,
                                chat_id,
                                messages: fresh,
                                from_cache: false,
                            });
                        }
                    }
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
        "chat.state" => {
            // Bendera berubah dari HP/perangkat lain (issue 3):
            // perbarui storage lokal lalu beri tahu UI.
            let chat_id = env
                .payload
                .get("chatId")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if chat_id.is_empty() {
                return;
            }
            let archived = env.payload.get("archived").and_then(|v| v.as_bool());
            let pinned = env.payload.get("pinned").and_then(|v| v.as_bool());
            let is_channel = env.payload.get("isChannel").and_then(|v| v.as_bool());
            let unread_count = env.payload.get("unreadCount").and_then(|v| v.as_i64());
            let muted_until = env
                .payload
                .get("mutedUntil")
                .and_then(|v| v.as_i64())
                .map(|v| if v == 0 { None } else { Some(v) });
            if let Some(v) = archived {
                let _ = storage.set_chat_archived(&account_id, &chat_id, v).await;
            }
            if let Some(v) = pinned {
                let _ = storage.set_chat_pinned(&account_id, &chat_id, v).await;
            }
            if let Some(v) = is_channel {
                let _ = storage.set_chat_channel(&account_id, &chat_id, v).await;
            }
            if let Some(v) = muted_until {
                let _ = storage.set_chat_muted(&account_id, &chat_id, v).await;
            }
            emit(AppEvent::ChatFlagsChanged {
                account_id,
                chat_id,
                archived,
                pinned,
                muted_until,
                is_channel,
                unread_count,
            });
        }
        "chat.flags.synced" => {
            emit(AppEvent::ChatFlagsSynced { account_id });
        }
        "status.updated" => {
            emit(AppEvent::StatusPageStale { account_id });
        }
        "channel.updated" => {
            let chat_id = env
                .payload
                .get("chatId")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            emit(AppEvent::ChannelPageStale {
                account_id,
                chat_id,
            });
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
        .list_messages_page(&acc.id, &acc.session_name, chat_id, 50, None, None, 0)
        .await
    {
        Ok(page) => {
            let msgs = page.items;
            emit(AppEvent::MessagesPagination {
                account_id: account_id.to_string(),
                chat_id: chat_id.to_string(),
                total: page.total,
                has_more: page.has_more,
            });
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

async fn account_client(
    storage: &Storage,
    keyring: &KeyringStore,
    embedded_api_key: Option<&str>,
    account_id: &str,
) -> Result<(Account, WahaClient), String> {
    let acc = find_account(storage, account_id)
        .await
        .ok_or_else(|| "Akun tidak ditemukan.".to_string())?;
    let client =
        build_client_for_instance(storage, keyring, embedded_api_key, &acc.instance_id).await?;
    Ok((acc, client))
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
    // BackendKind menentukan pemetaan endpoint: instance tertanam =
    // engine Go kustom; instance lain (Remote/Local) = WAHA resmi.
    let backend = if instance_id == EMBEDDED_INSTANCE_ID {
        BackendKind::Embedded
    } else {
        BackendKind::WahaOfficial
    };
    WahaClient::new(&inst.base_url, inst.kind, api_key, ca_path.as_deref())
        .map(|c| c.with_backend_kind(backend))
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
        "video/x-matroska" => Ok("mkv"),
        "video/x-msvideo" => Ok("avi"),
        "video/3gpp" | "video/3gpp2" => Ok("3gp"),
        "video/x-m4v" => Ok("m4v"),
        "image/bmp" | "image/x-ms-bmp" => Ok("bmp"),
        "image/heic" => Ok("heic"),
        "image/heif" => Ok("heif"),
        "image/tiff" => Ok("tiff"),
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

/// Tulis cache secara atomik; berkas lama dengan ukuran sama dipakai
/// ulang (unduh ulang pesan yang sama tidak menulis ulang 25 MB),
/// berkas terpotong dari crash sebelumnya diganti.
fn write_cache_file(target: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Ok(meta) = std::fs::metadata(target) {
        if meta.is_file() && meta.len() == bytes.len() as u64 {
            return Ok(());
        }
    }
    let tmp = target.with_extension(format!(
        "{}.tmp{}",
        target.extension().and_then(|e| e.to_str()).unwrap_or("bin"),
        std::process::id()
    ));
    std::fs::write(&tmp, bytes).map_err(|e| format!("Gagal menulis media terkelola: {e}"))?;
    std::fs::rename(&tmp, target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Gagal menyimpan media terkelola: {e}")
    })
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
    resolve_safe_media_path_kind(managed_media_dir, is_embedded, message_id, dl, false)
}

/// Varian yang memisahkan cache thumbnail dari berkas penuh: thumbnail
/// foto tidak boleh menimpa/menyamar sebagai foto resolusi penuh.
pub(crate) fn resolve_safe_media_path_kind(
    managed_media_dir: &Path,
    is_embedded: bool,
    message_id: &str,
    dl: &DownloadedMedia,
    thumb_only: bool,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(managed_media_dir)
        .map_err(|e| format!("Gagal membuat direktori media: {e}"))?;
    let canon_root = std::fs::canonicalize(managed_media_dir)
        .map_err(|e| format!("Gagal memverifikasi direktori media: {e}"))?;

    if is_embedded && !thumb_only {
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
    let cache_dir = canon_root.join(if thumb_only { "thumbs" } else { "downloads" });
    std::fs::create_dir_all(&cache_dir)
        .map_err(|e| format!("Gagal membuat subfolder cache media: {e}"))?;
    let canon_cache = std::fs::canonicalize(&cache_dir)
        .map_err(|e| format!("Gagal memverifikasi subfolder cache media: {e}"))?;

    let safe_name = if thumb_only {
        format!("{}.thumb.{}", sanitize_media_id(message_id), ext)
    } else {
        format!("{}.{}", sanitize_media_id(message_id), ext)
    };
    let target = canon_cache.join(safe_name);
    write_cache_file(&target, &dl.bytes)?;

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
    fn thumb_cache_is_separate_from_full_media() {
        let temp_dir = std::env::temp_dir().join(format!("wahadesk_s6_{}", Uuid::new_v4()));
        let managed = temp_dir.join("media");
        let dl = DownloadedMedia {
            bytes: b"JPEG_THUMB".to_vec(),
            content_type: "image/jpeg".into(),
            local_path: None,
            filename: None,
        };
        let thumb = resolve_safe_media_path_kind(&managed, false, "msg-1", &dl, true).unwrap();
        assert!(thumb.to_string_lossy().contains("thumbs"));
        assert!(thumb.to_string_lossy().contains(".thumb.jpg"));
        let full = resolve_safe_media_path_kind(&managed, false, "msg-1", &dl, false).unwrap();
        assert!(full.to_string_lossy().contains("downloads"));
        assert_ne!(thumb, full);
        // Tulis ulang ukuran sama = cache hit, isi tetap.
        let again = resolve_safe_media_path_kind(&managed, false, "msg-1", &dl, false).unwrap();
        assert_eq!(std::fs::read(&again).unwrap(), b"JPEG_THUMB");
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn media_download_error_explains_expired_full_media() {
        let err = media_download_error(true, false, "Galat HTTP 404: not found");
        assert!(err.contains("kedaluwarsa"));
        assert!(err.contains("Thumbnail tetap"));
        let thumb_err = media_download_error(false, true, "Galat HTTP 404: x");
        assert!(thumb_err.contains("Thumbnail tidak tersedia"));
        assert!(media_download_error(false, true, "timeout").contains("pratinjau"));
    }

    #[test]
    fn validated_extensions_cover_whatsapp_video_containers() {
        assert_eq!(validated_extension_for_mime("video/3gpp").unwrap(), "3gp");
        assert_eq!(
            validated_extension_for_mime("video/x-matroska").unwrap(),
            "mkv"
        );
        assert_eq!(validated_extension_for_mime("image/heic").unwrap(), "heic");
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

    fn reply_msg(msg_type: &str, body: &str) -> Message {
        Message {
            message_id: "STANZA1".into(),
            chat_id: "120363000000000000@g.us".into(),
            direction: MessageDirection::Inbound,
            msg_type: msg_type.into(),
            body: body.into(),
            sender_jid: Some("6281234567890:4@s.whatsapp.net".into()),
            ..Default::default()
        }
    }

    #[test]
    fn reply_target_participant_is_jid_never_display_name() {
        // Grup: participant = sender JID kanonis (device dibuang).
        let rt = ReplyTarget::from_message(
            &reply_msg("text", "halo"),
            "120363000000000000@g.us",
            Some("628999@s.whatsapp.net"),
            "Nama Tampilan",
        )
        .unwrap();
        assert_eq!(
            rt.participant_jid.as_deref(),
            Some("6281234567890@s.whatsapp.net")
        );
        assert_eq!(rt.display_name, "Nama Tampilan");

        // Grup LID: participant tetap JID LID (addressing yang benar).
        let mut lid = reply_msg("text", "halo");
        lid.sender_jid = Some("123456789012345@lid".into());
        let rt = ReplyTarget::from_message(&lid, "120363000000000000@g.us", None, "X").unwrap();
        assert_eq!(rt.participant_jid.as_deref(), Some("123456789012345@lid"));

        // Grup tanpa sender_jid: None (engine selesaikan dari cache),
        // BUKAN nama tampilan.
        let mut unknown = reply_msg("text", "halo");
        unknown.sender_jid = None;
        let rt =
            ReplyTarget::from_message(&unknown, "120363000000000000@g.us", None, "Nama").unwrap();
        assert_eq!(rt.participant_jid, None);

        // DM tanpa sender_jid: lawan bicara adalah participant.
        let rt = ReplyTarget::from_message(&unknown, "6281234567890@s.whatsapp.net", None, "Nama")
            .unwrap();
        assert_eq!(
            rt.participant_jid.as_deref(),
            Some("6281234567890@s.whatsapp.net")
        );

        // Pesan sendiri: participant = JID sendiri, tampilan "Anda".
        let mut own = reply_msg("text", "punyaku");
        own.direction = MessageDirection::Outbound;
        own.sender_jid = None;
        let rt = ReplyTarget::from_message(
            &own,
            "120363000000000000@g.us",
            Some("628999@s.whatsapp.net"),
            "Judul Grup",
        )
        .unwrap();
        assert_eq!(rt.participant_jid.as_deref(), Some("628999@s.whatsapp.net"));
        assert_eq!(rt.display_name, "Anda");

        // Ditarik / id lokal sementara: tidak bisa dibalas.
        let mut revoked = reply_msg("text", "x");
        revoked.is_revoked = true;
        assert!(ReplyTarget::from_message(&revoked, "6281@s.whatsapp.net", None, "N").is_none());
        let mut local = reply_msg("text", "x");
        local.message_id = "local-abc".into();
        assert!(ReplyTarget::from_message(&local, "6281@s.whatsapp.net", None, "N").is_none());
    }

    #[test]
    fn reply_target_quote_body_and_caption_per_type() {
        let rt = ReplyTarget::from_message(
            &reply_msg("image", "[Foto]"),
            "120363000000000000@g.us",
            None,
            "N",
        )
        .unwrap();
        assert_eq!(rt.quoted_body, "[Foto]");
        assert_eq!(rt.quoted_caption, None);

        let rt = ReplyTarget::from_message(
            &reply_msg("image", "liburan kemarin"),
            "120363000000000000@g.us",
            None,
            "N",
        )
        .unwrap();
        assert_eq!(rt.quoted_body, "[Foto] liburan kemarin");
        assert_eq!(rt.quoted_caption.as_deref(), Some("liburan kemarin"));

        let rt = ReplyTarget::from_message(
            &reply_msg("video", "[Video] klip"),
            "120363000000000000@g.us",
            None,
            "N",
        )
        .unwrap();
        assert_eq!(rt.quoted_caption.as_deref(), Some("klip"));

        let rt = ReplyTarget::from_message(
            &reply_msg("sticker", "[Stiker]"),
            "120363000000000000@g.us",
            None,
            "N",
        )
        .unwrap();
        assert_eq!(rt.quoted_body, "[Stiker]");
        assert_eq!(rt.quoted_type, "sticker");

        let mut doc = reply_msg("document", "laporan.pdf");
        doc.file_name = Some("laporan.pdf".into());
        doc.mime_type = Some("application/pdf".into());
        let rt = ReplyTarget::from_message(&doc, "120363000000000000@g.us", None, "N").unwrap();
        assert_eq!(rt.quoted_body, "[Dokumen] laporan.pdf");
        assert_eq!(rt.file_name.as_deref(), Some("laporan.pdf"));

        let rt = ReplyTarget::from_message(
            &reply_msg("location", "[Lokasi] Kantor"),
            "120363000000000000@g.us",
            None,
            "N",
        )
        .unwrap();
        assert_eq!(rt.quoted_caption.as_deref(), Some("Kantor"));
    }

    #[test]
    fn normalize_chat_id_preserves_lid_and_rejects_names() {
        assert_eq!(
            normalize_chat_id("123456789012345@lid"),
            "123456789012345@lid"
        );
        assert_eq!(
            normalize_chat_id("6281234567890@c.us"),
            "6281234567890@s.whatsapp.net"
        );
        assert_eq!(
            normalize_chat_id("6281234567890:7@s.whatsapp.net"),
            "6281234567890@s.whatsapp.net"
        );
        assert_eq!(
            normalize_chat_id("120363000000000000@g.us"),
            "120363000000000000@g.us"
        );
        assert_eq!(
            normalize_chat_id("+62 812-3456-7890"),
            "6281234567890@s.whatsapp.net"
        );
        assert_eq!(normalize_chat_id("Nama Tampilan"), "");
        assert_eq!(normalize_chat_id("nama@contoh.com"), "");
        assert!(is_user_jid("123@lid"));
        assert!(!is_user_jid("120363000000000000@g.us"));
        assert!(!is_user_jid("Nama Tampilan"));
    }
}
