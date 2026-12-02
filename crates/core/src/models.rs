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

#[derive(Debug, Clone, Serialize, Deserialize)]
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageDirection {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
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
