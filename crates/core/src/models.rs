use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionKind {
    Local,
    Remote,
}

impl ConnectionKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Remote => "remote",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "remote" => Self::Remote,
            _ => Self::Local,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WahaInstance {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub kind: ConnectionKind,
    /// Keyring entry identifier only — never holds the raw secret.
    pub keyring_entry: String,
    pub custom_ca_pem_path: Option<String>,
    pub active: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub instance_id: String,
    pub session_name: String,
    /// WhatsApp account JID (`me.id`) used to block duplicate bindings across instances (FR-010).
    pub me_id: Option<String>,
    pub display_name: Option<String>,
    pub status: String,
    pub engine_name: Option<String>,
    pub read_only: bool,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Chat {
    pub account_id: String,
    pub chat_id: String,
    pub name: String,
    pub unread_count: i64,
    pub last_message_ts: Option<i64>,
    pub last_message_preview: Option<String>,
    /// Local path reference only, never an arbitrary remote URL (FR-012).
    pub picture_ref: Option<String>,
    #[serde(default)]
    pub is_archived: bool,
    #[serde(default)]
    pub is_pinned: bool,
    #[serde(default)]
    pub is_channel: bool,
    #[serde(default)]
    pub is_favorite: bool,
    /// `None` = not muted, `Some(-1)` = muted forever, `Some(ts)` = muted until Unix timestamp.
    #[serde(default)]
    pub muted_until: Option<i64>,
    #[serde(default)]
    pub is_locked: bool,
    #[serde(default)]
    pub community_jid: Option<String>,
    /// Nama komunitas induk (dari GroupInfo parent), agar daftar chat bisa
    /// menandai grup komunitas tanpa membuka info grup / fetch komunitas.
    #[serde(default)]
    pub community_name: Option<String>,
    /// Grup pengumuman (default subgroup) sebuah komunitas.
    #[serde(default)]
    pub is_announcement: bool,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub participant_count: i64,
    /// Formatted phone when known (never derived from a LID).
    #[serde(default)]
    pub phone: Option<String>,
    /// Alternate LID JID when canonicalized to PN; lets storage merge
    /// legacy LID-keyed rows into this chat.
    #[serde(default)]
    pub lid: Option<String>,
    /// Arah pesan terakhir dari data nyata (DTO `lastMessage.fromMe` atau
    /// pesan terakhir tersimpan lokal). `None` = tidak diketahui, UI tidak
    /// boleh menebak centang dari prefiks teks preview.
    #[serde(default)]
    pub last_message_from_me: Option<bool>,
    /// Ack pesan terakhir (0=pending, 1=terkirim, 2=sampai, >=3=dibaca)
    /// bila diketahui dari DTO/storage; `None` = tanpa centang.
    #[serde(default)]
    pub last_message_ack: Option<i64>,
}

impl Chat {
    /// Ack untuk centang preview daftar chat: hanya bila pesan terakhir
    /// terbukti dari kita DAN ack-nya diketahui. Selain itu `None`
    /// (tanpa centang), termasuk pesan masuk yang berawalan centang.
    pub fn last_tick_ack(&self) -> Option<i64> {
        match (self.last_message_from_me, self.last_message_ack) {
            (Some(true), Some(ack)) => Some(ack),
            _ => None,
        }
    }

    pub fn is_muted_at(&self, now_ts: i64) -> bool {
        match self.muted_until {
            Some(ts) if ts < 0 => true,
            Some(ts) => ts > now_ts,
            None => false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageDirection {
    #[default]
    Inbound,
    Outbound,
}

impl MessageDirection {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Inbound => "inbound",
            Self::Outbound => "outbound",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "outbound" => Self::Outbound,
            _ => Self::Inbound,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Message {
    pub account_id: String,
    pub message_id: String,
    pub chat_id: String,
    pub direction: MessageDirection,
    pub msg_type: String,
    pub body: String,
    pub media_ref: Option<String>,
    pub ack: i64,
    pub timestamp: i64,
    pub is_edited: bool,
    pub is_revoked: bool,
    #[serde(default)]
    pub sender_jid: Option<String>,
    #[serde(default)]
    pub sender_name: Option<String>,
    #[serde(default)]
    pub sender_phone: Option<String>,
    #[serde(default)]
    pub quoted_id: Option<String>,
    #[serde(default)]
    pub quoted_sender: Option<String>,
    #[serde(default)]
    pub quoted_body: Option<String>,
    #[serde(default)]
    pub reaction: Option<String>,
    #[serde(default)]
    pub is_starred: bool,
    #[serde(default)]
    pub file_name: Option<String>,
    #[serde(default)]
    pub file_size: Option<i64>,
    #[serde(default)]
    pub mime_type: Option<String>,
    #[serde(default)]
    pub duration_s: Option<i64>,
    #[serde(default)]
    pub is_view_once: bool,
    #[serde(default)]
    pub expires_at: Option<i64>,
    /// Diteruskan dari chat lain (ContextInfo.IsForwarded).
    #[serde(default)]
    pub is_forwarded: bool,
    #[serde(default)]
    pub forwarding_score: i64,
    /// Unix detik sampai kapan pesan disematkan di chat; None = tidak.
    #[serde(default)]
    pub pinned_until: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatLabel {
    pub id: String,
    pub account_id: String,
    pub name: String,
    pub color_hex: String,
    pub is_local: bool,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupMember {
    pub jid: String,
    pub name: String,
    pub phone: String,
    pub is_admin: bool,
    #[serde(default)]
    pub is_super_admin: bool,
    /// Kode error server saat peserta gagal ditambah (0 = ok).
    #[serde(default)]
    pub error: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupMetadata {
    pub chat_id: String,
    pub name: String,
    pub description: String,
    pub community_jid: Option<String>,
    pub community_name: Option<String>,
    pub participant_count: usize,
    pub members: Vec<GroupMember>,
    pub is_announcement: bool,
    pub can_add_group: bool,
    /// Parent komunitas (GroupInfo.IsParent whatsmeow).
    #[serde(default)]
    pub is_community: bool,
    /// Peran sendiri: "superadmin" | "admin" | "member" | "" (tidak tahu).
    /// Gerbang UI admin memakai ini; engine tetap memeriksa ulang.
    #[serde(default)]
    pub my_role: String,
    /// Hanya admin yang dapat mengirim pesan (SetGroupAnnounce).
    #[serde(default)]
    pub announce_only: bool,
    /// Hanya admin yang dapat mengubah info grup (SetGroupLocked).
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub join_approval: bool,
    #[serde(default)]
    pub member_add_admin_only: bool,
    /// Peringatan parsial jujur (mis. grup jadi tapi deskripsi gagal).
    #[serde(default)]
    pub warning: Option<String>,
    #[serde(default)]
    pub failed_participants: Vec<String>,
}

impl GroupMetadata {
    pub fn am_admin(&self) -> bool {
        self.my_role == "admin" || self.my_role == "superadmin" || self.can_add_group
    }
}

/// Kontak terblokir dari GetBlocklist whatsmeow.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockedContact {
    pub jid: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub blocked: bool,
}

/// Saluran hasil CreateNewsletter whatsmeow.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatedChannel {
    pub chat_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub subscriber_count: i64,
    #[serde(default)]
    pub invite_code: String,
}

/// Perubahan pengaturan grup; None = tidak diubah.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupSettingsUpdate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub announce_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub join_approval: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member_add_admin_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub photo_base64: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remove_photo: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommunitySummary {
    pub jid: String,
    pub name: String,
    pub description: String,
    pub announcement_jid: Option<String>,
    /// Nama grup pengumuman dari GroupInfo (bukan JID mentah).
    #[serde(default)]
    pub announcement_name: Option<String>,
    #[serde(default)]
    pub announcement_joined: bool,
    pub joined_subgroups: Vec<String>,
    /// Detail subgrup yang diikuti beserta namanya dari GroupInfo, termasuk
    /// yang belum punya percakapan / di luar jendela chat. UI memakai ini,
    /// bukan mencari nama di daftar chat.
    #[serde(default)]
    pub joined_subgroup_details: Vec<GroupMetadata>,
    pub joinable_subgroups: Vec<GroupMetadata>,
    /// Error parsial per komunitas (mis. GetSubGroups timeout). Data lain
    /// tetap ditampilkan; kegagalan tidak senyap.
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaHubTabKind {
    Media,
    Documents,
    Links,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaHubSort {
    #[default]
    Newest,
    Oldest,
    NameAsc,
    SizeDesc,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaHubItem {
    pub account_id: String,
    pub message_id: String,
    pub chat_id: String,
    pub chat_name: String,
    pub sender_name: Option<String>,
    pub msg_type: String,
    pub body: String,
    pub media_ref: Option<String>,
    pub file_name: Option<String>,
    pub file_size_bytes: Option<i64>,
    pub mime_type: Option<String>,
    pub duration_s: Option<i64>,
    pub timestamp: i64,
}

/// Feature flags per §3.6 (new features default OFF until explicitly enabled).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeatureFlags {
    pub parity_ui: bool,
    pub engine_status_banner: bool,
    pub assistant: bool,
    pub assistant_mcp_server: bool,
    pub calls_audio: bool,
    pub calls_video: bool,
    pub calls_group: bool,
}

impl Default for FeatureFlags {
    fn default() -> Self {
        Self {
            parity_ui: true,
            engine_status_banner: true,
            assistant: false,
            assistant_mcp_server: false,
            calls_audio: false,
            calls_video: false,
            calls_group: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncCursor {
    pub account_id: String,
    pub chat_id: String,
    pub last_synced_ts: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityEvent {
    pub id: String,
    pub event_type: String,
    pub instance_id: Option<String>,
    pub outcome: String,
    pub metadata_redacted: String,
    pub created_at: DateTime<Utc>,
}

/// Engine-neutral session summary parsed from `GET /api/sessions` (FR-004, fixes A2).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub name: String,
    pub status: String,
    pub engine_name: Option<String>,
    pub me_id: Option<String>,
    pub me_push_name: Option<String>,
}

/// Categorized connection test outcome (FR-001).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionTestResult {
    Ok { session_count: usize },
    InvalidUrl(String),
    TlsFailed(String),
    Unauthorized401,
    Forbidden403,
    Timeout,
    Other(String),
}

impl ConnectionTestResult {
    pub fn label(&self) -> String {
        match self {
            Self::Ok { session_count } => format!("OK ({session_count} sesi ditemukan)"),
            Self::InvalidUrl(msg) => format!("URL tidak valid: {msg}"),
            Self::TlsFailed(msg) => format!("TLS gagal: {msg}"),
            Self::Unauthorized401 => "401 Unauthorized (API key tidak valid)".to_string(),
            Self::Forbidden403 => "403 Forbidden (scope API key tidak mencukupi)".to_string(),
            Self::Timeout => "Timeout (>10 detik)".to_string(),
            Self::Other(msg) => format!("Galat koneksi: {msg}"),
        }
    }
}

/// Status presence nyata dari engine (WAHA `presence.update` /
/// GET presence). Tidak pernah ditebak UI: tanpa event, subtitle faktual.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PresenceKind {
    Online,
    Offline,
    Typing,
    Recording,
    Paused,
}

impl PresenceKind {
    pub fn from_waha_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "online" | "available" => Some(Self::Online),
            "offline" | "unavailable" => Some(Self::Offline),
            "typing" | "composing" => Some(Self::Typing),
            "recording" => Some(Self::Recording),
            "paused" => Some(Self::Paused),
            _ => None,
        }
    }
}

/// Presence satu peserta dalam satu chat, cap waktu terima lokal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatPresence {
    pub chat_id: String,
    pub participant: String,
    pub kind: PresenceKind,
    /// Unix detik terakhir dilihat bila engine melaporkannya.
    pub last_seen_ts: Option<i64>,
    /// Unix detik event diterima; typing/recording basi setelah
    /// `TYPING_FRESH_SECS` agar indikator tidak menggantung selamanya.
    pub updated_at_ts: i64,
}

pub const TYPING_FRESH_SECS: i64 = 12;

impl ChatPresence {
    pub fn is_typing_fresh(&self, now_ts: i64) -> bool {
        matches!(self.kind, PresenceKind::Typing | PresenceKind::Recording)
            && now_ts.saturating_sub(self.updated_at_ts) <= TYPING_FRESH_SECS
            && self.updated_at_ts <= now_ts + TYPING_FRESH_SECS
    }
}

#[cfg(test)]
mod presence_and_tick_tests {
    use super::*;

    #[test]
    fn tick_only_from_real_outbound_ack() {
        let mut chat = Chat::default();
        // Pesan masuk berawalan centang: tanpa field nyata -> tanpa centang.
        chat.last_message_preview = Some("\u{2713} halo".into());
        assert_eq!(chat.last_tick_ack(), None);
        chat.last_message_from_me = Some(false);
        chat.last_message_ack = Some(3);
        assert_eq!(chat.last_tick_ack(), None);
        chat.last_message_from_me = Some(true);
        chat.last_message_ack = None;
        assert_eq!(chat.last_tick_ack(), None);
        chat.last_message_ack = Some(2);
        assert_eq!(chat.last_tick_ack(), Some(2));
    }

    #[test]
    fn typing_presence_expires() {
        let p = ChatPresence {
            chat_id: "1@c.us".into(),
            participant: "1@c.us".into(),
            kind: PresenceKind::Typing,
            last_seen_ts: None,
            updated_at_ts: 1_000,
        };
        assert!(p.is_typing_fresh(1_005));
        assert!(!p.is_typing_fresh(1_000 + TYPING_FRESH_SECS + 1));
        assert_eq!(
            PresenceKind::from_waha_str("composing"),
            Some(PresenceKind::Typing)
        );
        assert_eq!(PresenceKind::from_waha_str("???"), None);
    }
}
