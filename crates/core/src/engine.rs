use crate::models::{
    BlockedContact, CommunitySummary, CreatedChannel, GroupMetadata, GroupSettingsUpdate,
};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::pin::Pin;

/// Runtime capability contract advertised by an engine backend (§3.3, F2-05).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineCapabilities {
    pub appstate_sync: bool,
    pub labels_sync: bool,
    pub group_info: bool,
    pub communities: bool,
    pub status_post: bool,
    pub receipts_ack: bool,
    pub calls_audio_1to1: bool,
    pub calls_video_1to1: bool,
    pub calls_group: bool,
    pub remote_waha: bool,
    /// Presence (subscribe/event/GET) dicoba; gagal = subtitle faktual.
    #[serde(default)]
    pub presence: bool,
    /// Kirim start/stopTyping (atau presence typing) dari composer.
    #[serde(default)]
    pub typing: bool,
    /// Arsip via endpoint resmi WAHA POST .../chats/{id}/archive.
    #[serde(default)]
    pub archive_remote: bool,
    /// Blokir/buka blokir kontak (UpdateBlocklist whatsmeow; WAHA resmi
    /// POST /api/{session}/contacts/{id}/block|unblock).
    #[serde(default)]
    pub block_contact: bool,
    #[serde(default)]
    pub blocked_list: bool,
    /// Laporkan: tidak ada API whatsmeow/WAHA, selalu false saat ini.
    #[serde(default)]
    pub report_contact: bool,
    #[serde(default)]
    pub create_group: bool,
    #[serde(default)]
    pub create_community: bool,
    #[serde(default)]
    pub create_channel: bool,
    #[serde(default)]
    pub join_group_link: bool,
    /// Admin grup: peserta/nama/deskripsi/foto/pengaturan/tautan.
    #[serde(default)]
    pub group_admin: bool,
}

impl EngineCapabilities {
    /// Capabilities provided by the embedded Go (`whatsmeow`) sidecar engine.
    pub fn embedded_go() -> Self {
        Self {
            appstate_sync: true,
            labels_sync: false,
            group_info: true,
            communities: true,
            status_post: true,
            receipts_ack: true,
            calls_audio_1to1: false,
            calls_video_1to1: false,
            calls_group: false,
            remote_waha: false,
            // Embedded Go kustom: dicoba, kegagalan tidak dipalsukan.
            presence: true,
            typing: true,
            archive_remote: false,
            block_contact: true,
            blocked_list: true,
            report_contact: false,
            create_group: true,
            create_community: true,
            create_channel: true,
            join_group_link: true,
            group_admin: true,
        }
    }

    /// Fallback terbatas saat probe capabilities gagal/tidak diketahui:
    /// tidak mengklaim appstate/presence/typing apa pun.
    pub fn limited_unknown() -> Self {
        Self::default()
    }

    /// Safe fallback capabilities for external WAHA Remote instances where custom
    /// WahaDesk endpoints are unavailable.
    pub fn remote_waha_fallback() -> Self {
        Self {
            appstate_sync: false,
            labels_sync: false,
            group_info: false,
            communities: false,
            status_post: false,
            receipts_ack: true,
            calls_audio_1to1: false,
            calls_video_1to1: false,
            calls_group: false,
            remote_waha: true,
            // WAHA resmi mendukung presence/typing/arsip chat
            // (docs waha.devlike.pro/docs/how-to/presence/ dan /chats/).
            presence: true,
            typing: true,
            archive_remote: true,
            // WAHA resmi terverifikasi (swagger waha.devlike.pro):
            // block/unblock kontak dan buat saluran. Sisanya belum
            // terverifikasi bentuk payload-nya di WAHA Remote, jadi
            // jujur false (UI nonaktif beralasan, bukan gagal senyap).
            block_contact: true,
            blocked_list: false,
            report_contact: false,
            create_group: false,
            create_community: false,
            create_channel: true,
            join_group_link: false,
            group_admin: false,
        }
    }

    pub fn supports_any_calls(&self) -> bool {
        !self.remote_waha && (self.calls_audio_1to1 || self.calls_video_1to1 || self.calls_group)
    }
}

/// Engine health state machine for the Status Koneksi banner & rail indicator (§3.3, F4-18).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EngineHealth {
    #[default]
    Healthy,
    Connecting,
    Reconnecting {
        attempt: u32,
        next_in_s: u32,
    },
    Syncing {
        progress_pct: Option<u8>,
    },
    Offline,
    LoggedOut,
    TemporaryBan {
        until: Option<i64>,
    },
    EngineCrashed,
}

impl EngineHealth {
    pub fn is_healthy(&self) -> bool {
        matches!(self, Self::Healthy)
    }

    pub fn is_transient(&self) -> bool {
        matches!(self, Self::Connecting | Self::Reconnecting { .. })
    }
}

/// Chat app-state sync mutations forwarded to engine when `appstate_sync` is supported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ChatAppStateMutation {
    Mute { muted_until: Option<i64> },
    Pin { pinned: bool },
    Archive { archived: bool },
    Favorite { favorite: bool },
    Lock { locked: bool },
    MarkRead { read: bool },
    StarMessage { message_id: String, starred: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StatusPostPayload {
    Text {
        text: String,
        background_hex: String,
    },
    Media {
        media_kind: String,
        filename: String,
        mimetype: String,
        data_base64: String,
        caption: String,
    },
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Abstract backend contract separating UI/worker logic from specific WhatsApp engine transports (§3.3, F2-05).
pub trait EngineBackend: Send + Sync {
    fn capabilities(&self) -> EngineCapabilities;

    fn fetch_group_info<'a>(
        &'a self,
        session: &'a str,
        group_jid: &'a str,
    ) -> BoxFuture<'a, Result<GroupMetadata, String>>;

    fn fetch_communities<'a>(
        &'a self,
        session: &'a str,
    ) -> BoxFuture<'a, Result<Vec<CommunitySummary>, String>>;

    fn leave_group<'a>(
        &'a self,
        session: &'a str,
        group_jid: &'a str,
    ) -> BoxFuture<'a, Result<(), String>>;

    fn post_status<'a>(
        &'a self,
        session: &'a str,
        payload: StatusPostPayload,
    ) -> BoxFuture<'a, Result<String, String>>;

    fn set_contact_blocked<'a>(
        &'a self,
        session: &'a str,
        contact_jid: &'a str,
        blocked: bool,
    ) -> BoxFuture<'a, Result<Vec<BlockedContact>, String>>;

    fn list_blocked_contacts<'a>(
        &'a self,
        session: &'a str,
    ) -> BoxFuture<'a, Result<Vec<BlockedContact>, String>>;

    fn create_group<'a>(
        &'a self,
        session: &'a str,
        name: &'a str,
        participants: &'a [String],
        description: &'a str,
        community_jid: Option<&'a str>,
    ) -> BoxFuture<'a, Result<GroupMetadata, String>>;

    fn create_community<'a>(
        &'a self,
        session: &'a str,
        name: &'a str,
        description: &'a str,
    ) -> BoxFuture<'a, Result<GroupMetadata, String>>;

    fn create_channel<'a>(
        &'a self,
        session: &'a str,
        name: &'a str,
        description: &'a str,
    ) -> BoxFuture<'a, Result<CreatedChannel, String>>;

    fn group_invite_info<'a>(
        &'a self,
        session: &'a str,
        code: &'a str,
    ) -> BoxFuture<'a, Result<GroupMetadata, String>>;

    fn join_group_with_link<'a>(
        &'a self,
        session: &'a str,
        code: &'a str,
    ) -> BoxFuture<'a, Result<GroupMetadata, String>>;

    fn update_group_participants<'a>(
        &'a self,
        session: &'a str,
        group_jid: &'a str,
        action: &'a str,
        participants: &'a [String],
    ) -> BoxFuture<'a, Result<(), String>>;

    fn update_group_settings<'a>(
        &'a self,
        session: &'a str,
        group_jid: &'a str,
        settings: &'a GroupSettingsUpdate,
    ) -> BoxFuture<'a, Result<GroupMetadata, String>>;

    fn group_invite_link<'a>(
        &'a self,
        session: &'a str,
        group_jid: &'a str,
        reset: bool,
    ) -> BoxFuture<'a, Result<String, String>>;

    fn sync_chat_state<'a>(
        &'a self,
        session: &'a str,
        chat_jid: &'a str,
        mutation: ChatAppStateMutation,
    ) -> BoxFuture<'a, Result<bool, String>>;
}
