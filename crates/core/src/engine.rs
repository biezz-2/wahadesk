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
    /// Daftar status <24 jam bisa dimuat (embedded kustom). WAHA resmi
    /// tidak punya API daftar status; status masuk hanya via event.
    #[serde(default)]
    pub status_list: bool,
    /// Perpustakaan stiker tersinkron (embedded kustom). WAHA resmi hanya
    /// bisa mengirim stiker (sendSticker), bukan menyinkronkan library.
    #[serde(default)]
    pub sticker_sync: bool,
    /// Daftar saluran/newsletter yang diikuti bisa dimuat.
    #[serde(default)]
    pub channels: bool,
    /// API kontak (daftar/cek/foto profil) tersedia.
    #[serde(default)]
    pub contacts: bool,
    /// Bintang pesan tersinkron ke WhatsApp (appstate embedded /
    /// PUT /api/star WAHA resmi; GOWS tidak mendukung star).
    #[serde(default)]
    pub star_sync: bool,
    /// Nama engine backend bila diketahui dari probe nyata
    /// (mis. "NOWEB"/"GOWS"/"WEBJS"/"WPP"/"EMBEDDED-WHATSMEOW").
    #[serde(default)]
    pub engine_name: Option<String>,
    /// Versi server backend bila dilaporkan probe (WAHA resmi tidak
    /// selalu mengeksposnya; None = tidak diketahui, bukan tebakan).
    #[serde(default)]
    pub server_version: Option<String>,
    /// Kode pairing 8 karakter: embedded via whatsmeow PairPhone,
    /// WAHA Remote via endpoint resmi auth/request-code.
    #[serde(default)]
    pub pairing_code: bool,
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
            // Catatan: probe /api/capabilities engine saat ini tidak
            // melaporkan presence/typing, sehingga hasil probe nyata
            // false sampai engine mengimplementasikannya.
            presence: true,
            typing: true,
            archive_remote: false,
            status_list: true,
            sticker_sync: true,
            channels: true,
            contacts: false,
            star_sync: true,
            engine_name: Some("EMBEDDED-WHATSMEOW".into()),
            server_version: None,
            pairing_code: true,
            block_contact: true,
            blocked_list: true,
            report_contact: false,
            create_group: true,
            create_community: true,
            create_channel: true,
            join_group_link: true,
            group_admin: true,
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

    /// Capability WAHA resmi (Remote/Local eksternal) tanpa nama engine
    /// spesifik: hanya fitur yang didukung semua engine resmi
    /// (WEBJS/WPP/NOWEB/GOWS) menurut docs waha.devlike.pro.
    /// Archive/star tidak diklaim di sini karena GOWS tidak mendukungnya;
    /// gunakan `remote_waha_for_engine` setelah probe nyata.
    pub fn remote_waha_fallback() -> Self {
        Self {
            appstate_sync: false,
            labels_sync: false,
            // GET /api/{session}/groups/{groupId} resmi semua engine.
            group_info: true,
            // Tidak ada API komunitas di WAHA resmi.
            communities: false,
            // POST /api/{session}/status/text|image|video resmi.
            status_post: true,
            receipts_ack: true,
            calls_audio_1to1: false,
            calls_video_1to1: false,
            calls_group: false,
            remote_waha: true,
            presence: true,
            typing: true,
            archive_remote: false,
            pairing_code: true,
            // WAHA resmi terverifikasi: block/unblock kontak dan buat
            // saluran. Sisanya belum terverifikasi payload-nya di WAHA
            // Remote, jadi jujur false.
            block_contact: true,
            blocked_list: false,
            report_contact: false,
            create_group: false,
            create_community: false,
            create_channel: true,
            join_group_link: false,
            group_admin: false,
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
            // Tidak ada API daftar status / library stiker resmi.
            status_list: false,
            sticker_sync: false,
            channels: true,
            contacts: true,
            star_sync: false,
            engine_name: None,
            server_version: None,
        }
    }

    /// Capability WAHA resmi untuk engine tertentu hasil probe
    /// `GET /api/sessions` (field `engine.engine`). Perbedaan per engine
    /// dari tabel fitur docs: archive chat dan star message tidak ada di
    /// GOWS; sisanya sama untuk WEBJS/WPP/NOWEB/GOWS pada fitur yang
    /// dipakai WahaDesk. Engine tak dikenal -> fallback semua-engine
    /// dengan nama tetap dicatat apa adanya.
    pub fn remote_waha_for_engine(engine: Option<&str>) -> Self {
        let mut caps = Self::remote_waha_fallback();
        let name = engine.map(|e| e.trim().to_ascii_uppercase());
        match name.as_deref() {
            Some("WEBJS") | Some("WPP") | Some("NOWEB") => {
                caps.archive_remote = true;
                caps.star_sync = true;
            }
            Some("GOWS") => {
                caps.archive_remote = false;
                caps.star_sync = false;
            }
            _ => {}
        }
        caps.engine_name = name.filter(|n| !n.is_empty());
        caps
    }

    /// Probe WAHA resmi gagal (server mati/API key salah/bukan WAHA):
    /// hanya fakta "ini backend resmi" yang dipertahankan, semua fitur
    /// false agar UI tidak mengklaim apa pun.
    pub fn limited_remote_unknown() -> Self {
        Self {
            remote_waha: true,
            ..Self::default()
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

#[cfg(test)]
mod capability_mapping_tests {
    use super::*;

    #[test]
    fn remote_caps_per_engine_archive_and_star_gows_excluded() {
        for engine in ["WEBJS", "WPP", "NOWEB"] {
            let caps = EngineCapabilities::remote_waha_for_engine(Some(engine));
            assert!(
                caps.remote_waha && caps.archive_remote && caps.star_sync,
                "{engine}"
            );
            assert!(caps.group_info && caps.status_post && caps.channels && caps.contacts);
            assert!(!caps.communities && !caps.status_list && !caps.sticker_sync);
            assert!(!caps.appstate_sync && !caps.supports_any_calls());
            assert_eq!(caps.engine_name.as_deref(), Some(engine));
        }
        let gows = EngineCapabilities::remote_waha_for_engine(Some("gows"));
        assert!(!gows.archive_remote && !gows.star_sync);
        assert!(gows.group_info && gows.presence && gows.typing);
        assert_eq!(gows.engine_name.as_deref(), Some("GOWS"));

        let unknown = EngineCapabilities::remote_waha_for_engine(None);
        assert!(unknown.remote_waha && !unknown.archive_remote);
        assert_eq!(unknown.engine_name, None);
    }

    #[test]
    fn limited_remote_unknown_claims_nothing_but_remote_flag() {
        let caps = EngineCapabilities::limited_remote_unknown();
        assert!(caps.remote_waha);
        assert!(!caps.presence && !caps.group_info && !caps.status_post);
    }

    #[test]
    fn old_capabilities_payload_still_parses_with_defaults() {
        // Payload engine tertanam versi lama tanpa field baru.
        let caps: EngineCapabilities = serde_json::from_str(
            r#"{"appstate_sync":true,"labels_sync":false,"group_info":true,
                "communities":true,"status_post":true,"receipts_ack":true,
                "calls_audio_1to1":false,"calls_video_1to1":false,
                "calls_group":false,"remote_waha":false,"sticker_sync":true}"#,
        )
        .unwrap();
        assert!(caps.appstate_sync && caps.sticker_sync);
        assert!(!caps.status_list && !caps.channels && caps.engine_name.is_none());
    }
}
