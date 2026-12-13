//! Plumbing ringkasan chat lewat provider AI untuk worker.
//!
//! Konfigurasi provider dibaca dari penyimpanan lokal, API key dari
//! Windows Credential Manager / OS Keyring (tidak pernah masuk SQLite,
//! log, atau UI). Konteks ringkasan diambil dari cache lokal dengan
//! batas pesan/karakter; chat terkunci, pesan sekali lihat, pesan yang
//! ditarik, dan pesan kedaluwarsa selalu dikecualikan.

use crate::ui::assistant::SummaryScope;
use crate::worker::AssistantSummaryOutcome;
use chrono::Utc;
use uuid::Uuid;
use wahadesk_assistant::{
    build_provider, build_summary_transcript, load_provider_api_key, summarize_chat_with_provider,
    ProviderConfig, ProviderKind, ProviderSecret,
};
use wahadesk_core::{Message, MessageDirection};
use wahadesk_storage::Storage;

/// Memuat konfigurasi provider tersimpan (bila ada) beserta status
/// ada/tidaknya API key di OS Keyring. Nilai key tidak dikembalikan.
pub(crate) async fn load_saved_assistant_provider(
    storage: &Storage,
) -> (Option<ProviderConfig>, bool) {
    let records = storage.list_ai_providers().await.unwrap_or_default();
    let Some(rec) = records
        .iter()
        .find(|r| r.id == "default-provider")
        .or_else(|| records.first())
    else {
        return (None, false);
    };
    let config = ProviderConfig {
        id: rec.id.clone(),
        name: rec.name.clone(),
        kind: ProviderKind::from_db(&rec.kind),
        base_url: rec.base_url.clone(),
        model: rec.model.clone(),
        secret_ref: rec.secret_ref.clone(),
        max_tokens: Some(1024),
        timeout_secs: 45,
        consented_at: rec.consented_at,
    };
    let has_saved_key = load_provider_api_key(&config.secret_ref)
        .map(|s| !s.is_empty())
        .unwrap_or(false);
    (Some(config), has_saved_key)
}

fn provider_source_label(config: &ProviderConfig) -> String {
    let host = config
        .resolved_endpoint_url()
        .ok()
        .and_then(|u| {
            u.split("://")
                .nth(1)
                .map(|rest| rest.split('/').next().unwrap_or(rest).to_string())
        })
        .unwrap_or_else(|| config.base_url.clone());
    format!("Provider AI · {} · {}", config.model.trim(), host)
}

/// Mengumpulkan konteks ringkasan dari cache lokal.
/// Mengembalikan daftar (nama chat, pesan kronologis).
async fn gather_summary_context(
    storage: &Storage,
    account_id: &str,
    scope: SummaryScope,
    chat_id: Option<&str>,
) -> Result<Vec<(String, Vec<Message>)>, String> {
    match scope {
        SummaryScope::ActiveChat => {
            let chat_id = chat_id
                .ok_or_else(|| "Tidak ada chat aktif yang dipilih untuk diringkas.".to_string())?;
            let chat = storage
                .get_chat(account_id, chat_id)
                .await
                .map_err(|e| format!("Gagal membaca chat aktif dari cache lokal: {e}"))?
                .ok_or_else(|| "Chat aktif tidak ditemukan di cache lokal.".to_string())?;
            if chat.is_locked {
                return Err(
                    "Chat terkunci dikecualikan dari ringkasan provider maupun lokal.".into(),
                );
            }
            let messages = storage
                .list_messages(account_id, chat_id, 80, 0)
                .await
                .map_err(|e| format!("Gagal membaca pesan chat aktif: {e}"))?;
            Ok(vec![(chat.name, messages)])
        }
        SummaryScope::Unread => {
            let chats = storage
                .list_chats(account_id, 200, 0)
                .await
                .map_err(|e| format!("Gagal membaca daftar chat dari cache lokal: {e}"))?;
            let mut out: Vec<(String, Vec<Message>)> = Vec::new();
            for chat in chats
                .into_iter()
                .filter(|c| !c.is_locked && !c.is_archived && c.unread_count > 0)
                .take(10)
            {
                let want = chat.unread_count.clamp(1, 20) as usize;
                let mut messages = storage
                    .list_messages(account_id, &chat.chat_id, 50, 0)
                    .await
                    .unwrap_or_default();
                // Ambil pesan masuk terakhir sebanyak jumlah belum dibaca.
                let inbound: Vec<Message> = messages
                    .drain(..)
                    .filter(|m| m.direction == MessageDirection::Inbound)
                    .collect();
                let skip = inbound.len().saturating_sub(want);
                let mut picked: Vec<Message> = inbound.into_iter().skip(skip).collect();
                if picked.is_empty() {
                    // Cache pesan kosong: pakai pratinjau terakhir chat
                    // agar ringkasan tetap berdasarkan data nyata.
                    if let Some(preview) = chat
                        .last_message_preview
                        .clone()
                        .filter(|p| !p.trim().is_empty())
                    {
                        picked.push(Message {
                            account_id: account_id.to_string(),
                            chat_id: chat.chat_id.clone(),
                            direction: MessageDirection::Inbound,
                            msg_type: "text".into(),
                            body: preview,
                            ..Default::default()
                        });
                    }
                }
                if !picked.is_empty() {
                    out.push((chat.name, picked));
                }
            }
            Ok(out)
        }
    }
}

/// Jalur lengkap ringkasan provider: konfigurasi -> key -> konteks ->
/// transkrip terbatas -> POST /chat/completions -> audit tanpa isi chat.
pub(crate) async fn summarize_chat_via_provider(
    storage: &Storage,
    account_id: &str,
    session_id: &str,
    prompt: &str,
    scope: SummaryScope,
    chat_id: Option<&str>,
    redact: bool,
) -> AssistantSummaryOutcome {
    let (config, _) = load_saved_assistant_provider(storage).await;
    let Some(config) = config else {
        return AssistantSummaryOutcome::NotConfigured(
            "Provider AI belum dikonfigurasi di Setelan Asisten.".into(),
        );
    };
    let secret =
        load_provider_api_key(&config.secret_ref).unwrap_or_else(|_| ProviderSecret::default());
    if let Err(msg) = config.validate_for_use(&secret) {
        return AssistantSummaryOutcome::NotConfigured(msg);
    }

    let context = match gather_summary_context(storage, account_id, scope, chat_id).await {
        Ok(ctx) => ctx,
        Err(msg) => return AssistantSummaryOutcome::Failed(msg),
    };
    let transcript = build_summary_transcript(&context, redact, Utc::now().timestamp());
    if transcript.included_messages == 0 {
        return AssistantSummaryOutcome::Failed(
            "Tidak ada pesan dalam cakupan yang bisa diringkas (chat terkunci, pesan sekali lihat, dan pesan kedaluwarsa dikecualikan)."
                .into(),
        );
    }

    let provider = match build_provider(config.clone(), secret) {
        Ok(p) => p,
        Err(e) => {
            return AssistantSummaryOutcome::Failed(format!(
                "Konfigurasi provider tidak valid: {e}"
            ))
        }
    };
    let result =
        summarize_chat_with_provider(provider.as_ref(), prompt, scope.label(), &transcript.text)
            .await;

    // Audit lokal: hanya metadata, tidak pernah isi chat atau API key.
    let _ = storage
        .append_ai_audit(&wahadesk_storage::AiAuditRecord {
            id: Uuid::new_v4().to_string(),
            account_id: account_id.to_string(),
            session_id: Some(session_id.to_string()),
            tool_name: "ringkasan_provider".into(),
            args_summary: format!(
                "cakupan={} pesan={} terpotong={}",
                scope.label(),
                transcript.included_messages,
                transcript.truncated
            ),
            decision: "allow".into(),
            outcome: match &result {
                Ok(_) => "ok".into(),
                Err(e) => format!("error: {e}"),
            },
            provider_name: format!("{} ({})", config.name, config.model),
            created_at: Utc::now().timestamp(),
        })
        .await;

    match result {
        Ok(text) => AssistantSummaryOutcome::Provider {
            text,
            source_label: provider_source_label(&config),
            included_messages: transcript.included_messages,
            truncated: transcript.truncated,
        },
        Err(e) => AssistantSummaryOutcome::Failed(format!("Ringkasan provider gagal: {e}")),
    }
}
