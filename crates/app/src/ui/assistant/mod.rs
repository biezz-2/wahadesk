pub mod approval;
pub mod panel;
pub mod settings;
pub mod tool_card;
pub mod writing_help;

use wahadesk_assistant::{
    is_loopback_provider_url, validate_provider_url, ApprovalRequest, ProviderConfig, ProviderKind,
    SecurityPolicyEngine,
};
use wahadesk_core::{Chat, Message, MessageDirection};
use wahadesk_storage::AiAuditRecord;

#[derive(Debug, Clone)]
pub struct UiAssistantToolCard {
    pub tool_name: String,
    pub summary: String,
    pub is_error: bool,
}

#[derive(Debug, Clone)]
pub struct UiAssistantMessage {
    pub is_user: bool,
    pub text: String,
    pub tool_cards: Vec<UiAssistantToolCard>,
    /// Asal jawaban, ditampilkan apa adanya: ringkasan lokal vs provider
    /// AI (model + host) vs kegagalan provider. `None` untuk pesan pengguna.
    pub source_label: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UiAssistantSession {
    pub id: String,
    pub title: String,
    pub messages: Vec<UiAssistantMessage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssistantSettingsSubtab {
    Provider,
    Tools,
    PrivacyAndAudit,
}

/// Cakupan ringkasan yang diminta pengguna dari panel asisten.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SummaryScope {
    /// Pesan belum dibaca lintas chat (chat terkunci/arsip dikecualikan).
    Unread,
    /// Chat yang sedang aktif / chat sasaran tombol "Ringkas".
    ActiveChat,
}

impl SummaryScope {
    pub fn label(&self) -> &'static str {
        match self {
            SummaryScope::Unread => "pesan belum dibaca lintas chat",
            SummaryScope::ActiveChat => "chat aktif",
        }
    }
}

/// Permintaan ringkasan yang menunggu keputusan privasi pengguna
/// (kirim ke provider / pakai lokal / batal) atau antrean dari tombol
/// "Ringkas" di percakapan.
#[derive(Debug, Clone)]
pub struct PendingSummary {
    pub prompt: String,
    pub scope: SummaryScope,
    pub chat_id: Option<String>,
}

pub struct AssistantUiState {
    pub subtab: AssistantSettingsSubtab,
    pub policy: SecurityPolicyEngine,
    pub provider_cfg: ProviderConfig,
    pub provider_api_key_draft: String,
    pub provider_test_status: Option<String>,
    pub provider_consent_accepted: bool,
    /// Saklar khusus provider untuk ringkasan (terpisah dari saklar
    /// asisten secara keseluruhan), disimpan sebagai setting
    /// `assistant_provider_enabled`.
    pub provider_enabled: bool,
    /// `true` setelah konfigurasi provider termuat dari penyimpanan lokal
    /// (bukan sekadar nilai default di UI).
    pub provider_config_saved: bool,
    /// `true` bila ada API key tersimpan di Windows Credential Manager.
    /// Nilai key-nya sendiri tidak pernah masuk ke UI.
    pub provider_has_saved_key: bool,
    /// Persetujuan privasi sekali per sesi aplikasi sebelum isi chat
    /// pertama kali dikirim ke provider.
    pub provider_session_consented: bool,
    pub pending_summary: Option<PendingSummary>,
    pub queued_summary: Option<PendingSummary>,
    /// Permintaan ringkasan terakhir, untuk fallback lokal yang jujur
    /// bila provider ternyata belum siap/gagal di worker.
    pub last_summary: Option<PendingSummary>,
    /// ID sesi asisten yang ringkasan provider-nya sedang berjalan.
    pub summary_in_flight: Option<String>,
    pub sessions: Vec<UiAssistantSession>,
    pub active_session_idx: usize,
    pub input_draft: String,
    pub streaming_in_flight: bool,
    pub pending_approvals: Vec<ApprovalRequest>,
    pub focused_approval_id: Option<String>,
    pub editing_approval_body: Option<(String, String)>,
    pub audit_log: Vec<AiAuditRecord>,
    pub writing_help_open: bool,
    pub writing_help_result: Option<String>,
    pub mcp_running_addr: Option<String>,
    pub mcp_token_preview: Option<String>,
}

impl AssistantUiState {
    /// Provider siap dipakai untuk ringkasan: aktif, konfigurasi tersimpan
    /// + persetujuan tercatat, URL valid, model terisi, dan API key ada
    /// (atau runtime loopback lokal tanpa key).
    pub fn provider_usable(&self) -> bool {
        self.provider_enabled
            && self.provider_config_saved
            && self.provider_cfg.consented_at.is_some()
            && !self.provider_cfg.model.trim().is_empty()
            && validate_provider_url(&self.provider_cfg.base_url).is_ok()
            && (self.provider_has_saved_key
                || is_loopback_provider_url(&self.provider_cfg.base_url))
    }

    /// Label sumber ringkasan provider, mis. "Provider AI - gpt-4o-mini -
    /// api.openai.com". Host saja, tidak pernah memuat key.
    pub fn provider_source_label(&self) -> String {
        let host = self
            .provider_cfg
            .resolved_endpoint_url()
            .ok()
            .and_then(|u| {
                u.split("://")
                    .nth(1)
                    .map(|rest| rest.split('/').next().unwrap_or(rest).to_string())
            })
            .unwrap_or_else(|| self.provider_cfg.base_url.clone());
        format!(
            "Provider AI · {} · {}",
            self.provider_cfg.model.trim(),
            host
        )
    }
}

impl Default for AssistantUiState {
    fn default() -> Self {
        Self {
            subtab: AssistantSettingsSubtab::Provider,
            policy: SecurityPolicyEngine::default(),
            provider_cfg: ProviderConfig {
                id: "default-provider".into(),
                name: "Penyedia Utama".into(),
                kind: ProviderKind::OpenAi,
                base_url: "https://api.openai.com/v1".into(),
                model: "gpt-4o-mini".into(),
                secret_ref: "wahadesk-ai-default".into(),
                max_tokens: Some(1024),
                timeout_secs: 45,
                consented_at: None,
            },
            provider_api_key_draft: String::new(),
            provider_test_status: None,
            provider_consent_accepted: false,
            provider_enabled: true,
            provider_config_saved: false,
            provider_has_saved_key: false,
            provider_session_consented: false,
            pending_summary: None,
            queued_summary: None,
            last_summary: None,
            summary_in_flight: None,
            sessions: vec![UiAssistantSession {
                id: "sess-1".into(),
                title: "Sesi Baru".into(),
                messages: Vec::new(),
            }],
            active_session_idx: 0,
            input_draft: String::new(),
            streaming_in_flight: false,
            pending_approvals: Vec::new(),
            focused_approval_id: None,
            editing_approval_body: None,
            audit_log: Vec::new(),
            writing_help_open: false,
            writing_help_result: None,
            mcp_running_addr: None,
            mcp_token_preview: None,
        }
    }
}

/// Ringkasan lokal pesan belum dibaca (ekstraktif dari pratinjau chat,
/// tanpa AI, tanpa menandai terbaca, chat terkunci/arsip dikecualikan).
pub fn local_unread_summary(chats: &[Chat]) -> String {
    let lines: Vec<String> = chats
        .iter()
        .filter(|c| !c.is_locked && !c.is_archived && c.unread_count > 0)
        .take(5)
        .map(|c| {
            format!(
                "- {} ({} belum dibaca): {}",
                c.name,
                c.unread_count,
                c.last_message_preview.as_deref().unwrap_or("")
            )
        })
        .collect();
    if lines.is_empty() {
        "Tidak ditemukan pesan belum dibaca dalam cakupan.".to_string()
    } else {
        format!(
            "Pesan belum dibaca (tidak menandai terbaca, chat terkunci dikecualikan):\n{}",
            lines.join("\n")
        )
    }
}

/// Ringkasan lokal chat aktif: kutipan ekstraktif pesan teks terakhir,
/// jujur bahwa ini bukan ringkasan AI.
pub fn local_active_chat_summary(chat_name: &str, messages: &[Message]) -> String {
    let lines: Vec<String> = messages
        .iter()
        .filter(|m| !m.is_view_once && !m.is_revoked && !m.body.trim().is_empty())
        .rev()
        .take(10)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|m| {
            let sender = if m.direction == MessageDirection::Outbound {
                "Saya".to_string()
            } else {
                m.sender_name
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| chat_name.to_string())
            };
            let body: String = m.body.trim().chars().take(160).collect();
            format!("- {sender}: {body}")
        })
        .collect();
    if lines.is_empty() {
        format!("Tidak ada pesan teks yang bisa diringkas secara lokal dari chat \"{chat_name}\".")
    } else {
        format!(
            "Kutipan pesan terakhir dari chat \"{chat_name}\" (ekstraktif lokal, bukan ringkasan AI):\n{}",
            lines.join("\n")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_usable_requires_saved_consent_key_and_enabled() {
        let mut st = AssistantUiState::default();
        assert!(!st.provider_usable(), "default belum terkonfigurasi");
        st.provider_config_saved = true;
        st.provider_cfg.consented_at = Some(1);
        assert!(!st.provider_usable(), "remote tanpa key belum siap");
        st.provider_has_saved_key = true;
        assert!(st.provider_usable());
        st.provider_enabled = false;
        assert!(!st.provider_usable(), "nonaktif berarti ringkasan lokal");
        st.provider_enabled = true;
        st.provider_cfg.base_url = "http://127.0.0.1:11434/v1".into();
        st.provider_has_saved_key = false;
        assert!(st.provider_usable(), "loopback lokal boleh tanpa key");
        assert!(st.provider_source_label().contains("127.0.0.1:11434"));
    }

    #[test]
    fn local_summaries_exclude_locked_and_view_once() {
        let chats = vec![
            Chat {
                name: "Terbuka".into(),
                unread_count: 2,
                last_message_preview: Some("halo".into()),
                ..Default::default()
            },
            Chat {
                name: "Terkunci".into(),
                unread_count: 9,
                is_locked: true,
                last_message_preview: Some("rahasia".into()),
                ..Default::default()
            },
        ];
        let out = local_unread_summary(&chats);
        assert!(out.contains("Terbuka"));
        assert!(!out.contains("rahasia"));

        let mut vo = Message {
            body: "sekali lihat".into(),
            msg_type: "text".into(),
            ..Default::default()
        };
        vo.is_view_once = true;
        let msgs = vec![
            Message {
                body: "rapat jam 9".into(),
                msg_type: "text".into(),
                ..Default::default()
            },
            vo,
        ];
        let out = local_active_chat_summary("Grup", &msgs);
        assert!(out.contains("rapat jam 9"));
        assert!(!out.contains("sekali lihat"));
    }
}
