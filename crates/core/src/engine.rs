use crate::models::{CommunitySummary, GroupMetadata};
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
    #[serde(default)]
    pub message_edit: bool,
    #[serde(default)]
    pub message_revoke: bool,
    #[serde(default)]
    pub message_delete_for_me: bool,
    #[serde(default)]
    pub message_forward: bool,
    #[serde(default)]
    pub message_pin: bool,
    #[serde(default)]
    pub send_poll: bool,
    #[serde(default)]
    pub send_location: bool,
    #[serde(default)]
    pub send_contact: bool,
    #[serde(default)]
    pub send_gif_mp4: bool,
    #[serde(default)]
    pub send_gif_raw: bool,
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
            message_edit: true,
            message_revoke: true,
            message_delete_for_me: true,
            message_forward: true,
            message_pin: true,
            send_poll: true,
            send_location: true,
            send_contact: true,
            send_gif_mp4: true,
            send_gif_raw: false,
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
            // WAHA resmi: edit/revoke/forward/pin/poll/lokasi/kontak ada;
            // hapus-untuk-saya tidak ada endpoint resmi.
            message_edit: true,
            message_revoke: true,
            message_delete_for_me: false,
            message_forward: true,
            message_pin: true,
            send_poll: true,
            send_location: true,
            send_contact: true,
            send_gif_mp4: true,
            send_gif_raw: false,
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

    fn sync_chat_state<'a>(
        &'a self,
        session: &'a str,
        chat_jid: &'a str,
        mutation: ChatAppStateMutation,
    ) -> BoxFuture<'a, Result<bool, String>>;
}
