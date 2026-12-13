use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;
use tokio::sync::mpsc;
use url::Url;
use wahadesk_core::redact_secret;
use wahadesk_waha_client::KeyringStore;

pub const ANTHROPIC_API_VERSION: &str = "2023-06-01";
pub const DEFAULT_ANTHROPIC_MAX_TOKENS: u32 = 2048;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("URL penyedia tidak valid: {0}")]
    InvalidUrl(String),
    #[error("Penyedia remote wajib menggunakan HTTPS (HTTP polos hanya diizinkan untuk localhost/127.0.0.1)")]
    InsecureUrl,
    #[error("Gagal koneksi HTTP ke penyedia AI: {0}")]
    Http(String),
    #[error("Penyedia mengembalikan HTTP {status}: {body}")]
    ApiStatus { status: u16, body: String },
    #[error("Gagal mengurai respons stream penyedia: {0}")]
    Parse(String),
    #[error("Permintaan dibatalkan oleh pengguna")]
    Cancelled,
    #[error("Waktu permintaan ke penyedia AI habis (timeout)")]
    Timeout,
    #[error("Gagal mengakses OS Keyring: {0}")]
    Keyring(String),
}

impl ProviderError {
    /// Returns true if the error is eligible for exponential backoff retry (429 / 5xx).
    pub fn is_retryable(&self) -> bool {
        match self {
            ProviderError::ApiStatus { status, .. } => *status == 429 || *status >= 500,
            ProviderError::Timeout => true,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    OpenAi,
    Anthropic,
}

impl ProviderKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "anthropic" => Self::Anthropic,
            _ => Self::OpenAi,
        }
    }
}

/// Wrapper holding an API key in memory with strictly redacted `Debug` & `Display` (F8-04).
#[derive(Clone, Default)]
pub struct ProviderSecret(String);

impl ProviderSecret {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }
}

impl std::fmt::Debug for ProviderSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(redact_secret(&self.0))
    }
}

impl std::fmt::Display for ProviderSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// Configuration for an OpenAI-compatible or Anthropic-compatible provider (F8-01, F8-02, F8-07).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub id: String,
    pub name: String,
    pub kind: ProviderKind,
    pub base_url: String,
    pub model: String,
    pub secret_ref: String,
    pub max_tokens: Option<u32>,
    pub timeout_secs: u64,
    pub consented_at: Option<i64>,
}

impl ProviderConfig {
    pub fn resolved_endpoint_url(&self) -> Result<String, ProviderError> {
        let validated = validate_provider_url(&self.base_url)?;
        let base = validated.trim_end_matches('/');
        match self.kind {
            ProviderKind::OpenAi => {
                if base.ends_with("/chat/completions") {
                    Ok(base.to_string())
                } else {
                    Ok(format!("{base}/chat/completions"))
                }
            }
            ProviderKind::Anthropic => {
                if base.ends_with("/v1/messages") {
                    Ok(base.to_string())
                } else if base.ends_with("/v1") {
                    Ok(format!("{base}/messages"))
                } else {
                    Ok(format!("{base}/v1/messages"))
                }
            }
        }
    }

    pub fn resolved_models_url(&self) -> Result<String, ProviderError> {
        let validated = validate_provider_url(&self.base_url)?;
        let base = validated.trim_end_matches('/');
        match self.kind {
            ProviderKind::OpenAi => {
                let root = base.strip_suffix("/chat/completions").unwrap_or(base);
                Ok(format!("{root}/models"))
            }
            ProviderKind::Anthropic => {
                let root = base
                    .strip_suffix("/v1/messages")
                    .or_else(|| base.strip_suffix("/messages"))
                    .unwrap_or(base);
                if root.ends_with("/v1") {
                    Ok(format!("{root}/models"))
                } else {
                    Ok(format!("{root}/v1/models"))
                }
            }
        }
    }

    /// F8-07: Human-readable privacy consent text shown before first call to this provider.
    pub fn consent_notice(&self) -> String {
        let endpoint = self
            .resolved_endpoint_url()
            .unwrap_or_else(|_| self.base_url.clone());
        format!(
            "Asisten akan mengirim pertanyaan Anda beserta potongan pesan dari chat yang berada dalam cakupan ke:\n{endpoint}\n(Model: {}).\nChat terkunci, pesan sekali lihat, dan pesan kedaluwarsa selalu dikecualikan. Redaksi OTP/kartu/token aktif secara default.",
            self.model
        )
    }
}

/// F8-07: Enforces HTTPS for all remote AI endpoints while permitting localhost / 127.0.0.1 / [::1]
/// for local LLM runtimes (Ollama, LM Studio, llama.cpp server).
pub fn validate_provider_url(raw: &str) -> Result<String, ProviderError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ProviderError::InvalidUrl("Base URL kosong".into()));
    }
    let parsed = Url::parse(trimmed).map_err(|e| ProviderError::InvalidUrl(e.to_string()))?;
    // Kredensial/query/fragment di URL rawan bocor ke log dan riwayat;
    // API key hanya boleh lewat header Authorization / x-api-key.
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(ProviderError::InvalidUrl(
            "Base URL tidak boleh memuat nama pengguna/kata sandi; isi API key di kolom API Key"
                .into(),
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(ProviderError::InvalidUrl(
            "Base URL tidak boleh memuat query (?...) atau fragment (#...)".into(),
        ));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| ProviderError::InvalidUrl("Host tidak ditemukan".into()))?;
    let is_loopback = matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]");
    match parsed.scheme() {
        "https" => Ok(trimmed.trim_end_matches('/').to_string()),
        "http" if is_loopback => Ok(trimmed.trim_end_matches('/').to_string()),
        "http" => Err(ProviderError::InsecureUrl),
        other => Err(ProviderError::InvalidUrl(format!(
            "Skema '{other}' tidak didukung; gunakan https://"
        ))),
    }
}

/// `true` bila base URL menunjuk runtime lokal (Ollama/LM Studio/dll.)
/// yang lazimnya tidak membutuhkan API key.
pub fn is_loopback_provider_url(raw: &str) -> bool {
    Url::parse(raw.trim())
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .map(|h| matches!(h.as_str(), "localhost" | "127.0.0.1" | "::1" | "[::1]"))
        .unwrap_or(false)
}

impl ProviderConfig {
    /// Syarat provider boleh dipakai mengirim isi chat: URL valid, model
    /// terisi, persetujuan privasi tercatat, dan API key tersedia
    /// (kecuali runtime loopback lokal yang memang tanpa key).
    /// Pesan galat siap ditampilkan ke pengguna.
    pub fn validate_for_use(&self, secret: &ProviderSecret) -> Result<(), String> {
        validate_provider_url(&self.base_url).map_err(|e| e.to_string())?;
        if self.model.trim().is_empty() {
            return Err("Nama model provider belum diisi di Setelan Asisten.".into());
        }
        if self.consented_at.is_none() {
            return Err(
                "Persetujuan privasi provider belum tercatat; simpan ulang penyedia di Setelan Asisten."
                    .into(),
            );
        }
        if secret.is_empty() && !is_loopback_provider_url(&self.base_url) {
            return Err(
                "API key provider belum tersimpan di Windows Credential Manager; isi di Setelan Asisten."
                    .into(),
            );
        }
        Ok(())
    }
}

/// Menghapus kemunculan API key dari teks galat provider sebelum teks itu
/// ditampilkan/disimpan, lalu memotongnya. Provider yang memantulkan key
/// di body galat tidak boleh membocorkannya ke UI atau log.
pub(crate) fn scrub_secret_from_error(text: &str, secret: &ProviderSecret) -> String {
    let cleaned = if secret.is_empty() {
        text.to_string()
    } else {
        text.replace(secret.expose(), "[REDACTED]")
    };
    cleaned.chars().take(400).collect()
}

/// F8-04: Persists API key ONLY into Windows Credential Manager / OS Keyring (never SQLite).
pub fn store_provider_api_key(secret_ref: &str, api_key: &str) -> Result<(), ProviderError> {
    let store = KeyringStore::new();
    store
        .save_secret(secret_ref, api_key)
        .map_err(|e| ProviderError::Keyring(e.to_string()))
}

pub fn load_provider_api_key(secret_ref: &str) -> Result<ProviderSecret, ProviderError> {
    let store = KeyringStore::new();
    store
        .load_secret(secret_ref)
        .map(ProviderSecret::new)
        .map_err(|e| ProviderError::Keyring(e.to_string()))
}

/// Menghapus API key provider dari Windows Credential Manager / OS Keyring.
pub fn delete_provider_api_key(secret_ref: &str) -> Result<(), ProviderError> {
    let store = KeyringStore::new();
    store
        .delete_secret(secret_ref)
        .map_err(|e| ProviderError::Keyring(e.to_string()))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallRequest {
    pub id: String,
    pub name: String,
    /// Raw JSON string accumulated from stream deltas (validated before execution per F8-05).
    pub arguments_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
    #[serde(default)]
    pub tool_calls: Vec<ToolCallRequest>,
    #[serde(default)]
    pub tool_call_id: Option<String>,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::System,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::User,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }

    pub fn assistant(content: impl Into<String>, tool_calls: Vec<ToolCallRequest>) -> Self {
        Self {
            role: ChatRole::Assistant,
            content: content.into(),
            tool_calls,
            tool_call_id: None,
        }
    }

    pub fn tool_result(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::Tool,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id.into()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TurnRequest {
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolDefinition>,
    pub max_tokens: Option<u32>,
}

#[derive(Debug, Clone)]
pub enum StreamDelta {
    Text(String),
    ToolCallStarted { id: String, name: String },
}

#[derive(Debug, Clone, Default)]
pub struct TurnResponse {
    pub text: String,
    pub tool_calls: Vec<ToolCallRequest>,
    pub stop_reason: Option<String>,
    pub estimated_tokens: u32,
}

#[derive(Debug, Clone)]
pub struct ConnectionCheckReport {
    pub endpoint_url: String,
    pub auth_ok: bool,
    pub streaming_ok: bool,
    pub supports_tools: bool,
    pub message: String,
}

/// F8-01: Unified trait implemented by both OpenAI-compatible and Anthropic-compatible adapters.
pub trait Provider: Send + Sync {
    fn config(&self) -> &ProviderConfig;

    fn stream_turn<'a>(
        &'a self,
        req: &'a TurnRequest,
        delta_tx: Option<mpsc::UnboundedSender<StreamDelta>>,
        cancel: Arc<AtomicBool>,
    ) -> BoxFuture<'a, Result<TurnResponse, ProviderError>>;

    fn list_models<'a>(&'a self) -> BoxFuture<'a, Result<Vec<String>, ProviderError>>;
}

fn build_http_client(timeout_secs: u64) -> Result<reqwest::Client, ProviderError> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(timeout_secs.clamp(1, 300)))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| ProviderError::Http(e.to_string()))
}

// =============================================================================
// Adapter 1: OpenAI-Compatible Provider ({base}/chat/completions)
// =============================================================================

pub struct OpenAiProvider {
    config: ProviderConfig,
    secret: ProviderSecret,
    http: reqwest::Client,
}

impl OpenAiProvider {
    pub fn new(config: ProviderConfig, secret: ProviderSecret) -> Result<Self, ProviderError> {
        let _ = config.resolved_endpoint_url()?;
        let http = build_http_client(config.timeout_secs)?;
        Ok(Self {
            config,
            secret,
            http,
        })
    }

    fn build_request_body(&self, req: &TurnRequest) -> Value {
        let mut msgs = Vec::with_capacity(req.messages.len());
        for m in &req.messages {
            match m.role {
                ChatRole::System => msgs.push(json!({ "role": "system", "content": m.content })),
                ChatRole::User => msgs.push(json!({ "role": "user", "content": m.content })),
                ChatRole::Assistant => {
                    if m.tool_calls.is_empty() {
                        msgs.push(json!({ "role": "assistant", "content": m.content }));
                    } else {
                        let tcs: Vec<Value> = m
                            .tool_calls
                            .iter()
                            .map(|tc| {
                                json!({
                                    "id": tc.id,
                                    "type": "function",
                                    "function": {
                                        "name": tc.name,
                                        "arguments": tc.arguments_json,
                                    }
                                })
                            })
                            .collect();
                        msgs.push(json!({
                            "role": "assistant",
                            "content": if m.content.is_empty() { Value::Null } else { json!(m.content) },
                            "tool_calls": tcs,
                        }));
                    }
                }
                ChatRole::Tool => {
                    msgs.push(json!({
                        "role": "tool",
                        "tool_call_id": m.tool_call_id.as_deref().unwrap_or(""),
                        "content": m.content,
                    }));
                }
            }
        }

        let mut body = json!({
            "model": self.config.model,
            "messages": msgs,
            "stream": true,
        });
        if let Some(mt) = req.max_tokens.or(self.config.max_tokens) {
            body["max_tokens"] = json!(mt);
        }
        // F9-S09: Disabled tools are never passed in `req.tools` so they are omitted completely.
        if !req.tools.is_empty() {
            let tools: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": t.name,
                            "description": t.description,
                            "parameters": t.input_schema,
                        }
                    })
                })
                .collect();
            body["tools"] = Value::Array(tools);
        }
        body
    }
}

impl Provider for OpenAiProvider {
    fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn stream_turn<'a>(
        &'a self,
        req: &'a TurnRequest,
        delta_tx: Option<mpsc::UnboundedSender<StreamDelta>>,
        cancel: Arc<AtomicBool>,
    ) -> BoxFuture<'a, Result<TurnResponse, ProviderError>> {
        Box::pin(async move {
            if cancel.load(Ordering::SeqCst) {
                return Err(ProviderError::Cancelled);
            }
            let url = self.config.resolved_endpoint_url()?;
            let body = self.build_request_body(req);

            let mut http_req = self.http.post(&url).json(&body);
            if !self.secret.is_empty() {
                http_req = http_req.header(
                    reqwest::header::AUTHORIZATION,
                    format!("Bearer {}", self.secret.expose()),
                );
            }

            let resp = http_req.send().await.map_err(|e| {
                if e.is_timeout() {
                    ProviderError::Timeout
                } else {
                    ProviderError::Http(e.to_string())
                }
            })?;
            let status = resp.status().as_u16();
            if !(200..300).contains(&status) {
                let err_body = resp.text().await.unwrap_or_default();
                return Err(ProviderError::ApiStatus {
                    status,
                    body: scrub_secret_from_error(&err_body, &self.secret),
                });
            }

            let mut stream = resp.bytes_stream();
            let mut buffer = String::new();
            // Salinan mentah terbatas untuk provider yang mengabaikan
            // stream=true dan membalas JSON biasa (bukan SSE).
            let mut raw_all = String::new();
            let mut saw_sse_data = false;
            let mut full_text = String::new();
            let mut tool_acc: BTreeMap<usize, ToolCallRequest> = BTreeMap::new();
            let mut stop_reason: Option<String> = None;

            while let Some(chunk_res) = stream.next().await {
                if cancel.load(Ordering::SeqCst) {
                    return Err(ProviderError::Cancelled);
                }
                let chunk = chunk_res.map_err(|e| {
                    if e.is_timeout() {
                        ProviderError::Timeout
                    } else {
                        ProviderError::Http(scrub_secret_from_error(
                            &e.to_string(),
                            &self.secret,
                        ))
                    }
                })?;
                let chunk_text = String::from_utf8_lossy(&chunk);
                if raw_all.len() < 1_048_576 {
                    raw_all.push_str(&chunk_text);
                }
                buffer.push_str(&chunk_text);

                while let Some(nl_pos) = buffer.find('\n') {
                    let line = buffer[..nl_pos].trim().to_string();
                    buffer.drain(..=nl_pos);
                    if line.is_empty() || line.starts_with(':') {
                        continue;
                    }
                    if line.starts_with("data:") {
                        saw_sse_data = true;
                    }
                    let Some(payload) = line.strip_prefix("data:").map(str::trim) else {
                        continue;
                    };
                    if payload == "[DONE]" {
                        break;
                    }
                    let val: Value = serde_json::from_str(payload)
                        .map_err(|e| ProviderError::Parse(e.to_string()))?;
                    let Some(choice) = val
                        .get("choices")
                        .and_then(|c| c.as_array())
                        .and_then(|a| a.first())
                    else {
                        continue;
                    };
                    if let Some(fr) = choice.get("finish_reason").and_then(|v| v.as_str()) {
                        stop_reason = Some(fr.to_string());
                    }
                    let Some(delta) = choice.get("delta") else {
                        continue;
                    };
                    if let Some(txt) = delta.get("content").and_then(|v| v.as_str()) {
                        if !txt.is_empty() {
                            full_text.push_str(txt);
                            if let Some(ref tx) = delta_tx {
                                let _ = tx.send(StreamDelta::Text(txt.to_string()));
                            }
                        }
                    }
                    if let Some(tcs) = delta.get("tool_calls").and_then(|v| v.as_array()) {
                        for tc in tcs {
                            let idx =
                                tc.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                            let entry = tool_acc.entry(idx).or_insert_with(|| ToolCallRequest {
                                id: String::new(),
                                name: String::new(),
                                arguments_json: String::new(),
                            });
                            let had_name = !entry.name.is_empty();
                            if let Some(id) = tc.get("id").and_then(|v| v.as_str()) {
                                if !id.is_empty() {
                                    entry.id = id.to_string();
                                }
                            }
                            if let Some(func) = tc.get("function") {
                                if let Some(name) = func.get("name").and_then(|v| v.as_str()) {
                                    entry.name.push_str(name);
                                }
                                if let Some(args) = func.get("arguments").and_then(|v| v.as_str()) {
                                    entry.arguments_json.push_str(args);
                                }
                            }
                            if !had_name && !entry.name.is_empty() {
                                if let Some(ref tx) = delta_tx {
                                    let _ = tx.send(StreamDelta::ToolCallStarted {
                                        id: entry.id.clone(),
                                        name: entry.name.clone(),
                                    });
                                }
                            }
                        }
                    }
                }
            }

            if !saw_sse_data && full_text.is_empty() && tool_acc.is_empty() {
                // Bukan SSE: coba tafsirkan sebagai JSON chat completion
                // biasa; selain itu ini galat parse yang jujur, bukan
                // jawaban kosong yang senyap.
                let raw = raw_all.trim();
                if !raw.is_empty() {
                    let val: Value = serde_json::from_str(raw).map_err(|e| {
                        ProviderError::Parse(format!(
                            "respons provider bukan SSE maupun JSON valid: {e}"
                        ))
                    })?;
                    if let Some(content) = val
                        .get("choices")
                        .and_then(|c| c.as_array())
                        .and_then(|a| a.first())
                        .and_then(|c| c.get("message"))
                        .and_then(|m| m.get("content"))
                        .and_then(|c| c.as_str())
                    {
                        full_text = content.to_string();
                        if let Some(ref tx) = delta_tx {
                            let _ = tx.send(StreamDelta::Text(full_text.clone()));
                        }
                    } else if let Some(err_msg) = val
                        .get("error")
                        .and_then(|e| e.get("message"))
                        .and_then(|m| m.as_str())
                    {
                        return Err(ProviderError::ApiStatus {
                            status: 200,
                            body: scrub_secret_from_error(err_msg, &self.secret),
                        });
                    } else {
                        return Err(ProviderError::Parse(
                            "respons JSON provider tidak memuat choices[0].message.content"
                                .into(),
                        ));
                    }
                }
            }

            let tool_calls: Vec<ToolCallRequest> = tool_acc.into_values().collect();
            let est_tokens = ((full_text.len()
                + tool_calls
                    .iter()
                    .map(|t| t.arguments_json.len())
                    .sum::<usize>())
                / 4) as u32;
            Ok(TurnResponse {
                text: full_text,
                tool_calls,
                stop_reason,
                estimated_tokens: est_tokens,
            })
        })
    }

    fn list_models<'a>(&'a self) -> BoxFuture<'a, Result<Vec<String>, ProviderError>> {
        Box::pin(async move {
            let url = self.config.resolved_models_url()?;
            let mut req = self.http.get(&url);
            if !self.secret.is_empty() {
                req = req.header(
                    reqwest::header::AUTHORIZATION,
                    format!("Bearer {}", self.secret.expose()),
                );
            }
            let resp = req
                .send()
                .await
                .map_err(|e| ProviderError::Http(e.to_string()))?;
            let status = resp.status().as_u16();
            if !(200..300).contains(&status) {
                let body = resp.text().await.unwrap_or_default();
                return Err(ProviderError::ApiStatus {
                    status,
                    body: scrub_secret_from_error(&body, &self.secret),
                });
            }
            let val: Value = resp
                .json()
                .await
                .map_err(|e| ProviderError::Parse(e.to_string()))?;
            let mut models: Vec<String> = val
                .get("data")
                .and_then(|d| d.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|m| m.get("id").and_then(|v| v.as_str()).map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            models.sort();
            Ok(models)
        })
    }
}

// =============================================================================
// Adapter 2: Anthropic-Compatible Provider ({base}/v1/messages)
// =============================================================================

pub struct AnthropicProvider {
    config: ProviderConfig,
    secret: ProviderSecret,
    http: reqwest::Client,
}

impl AnthropicProvider {
    pub fn new(config: ProviderConfig, secret: ProviderSecret) -> Result<Self, ProviderError> {
        let _ = config.resolved_endpoint_url()?;
        let http = build_http_client(config.timeout_secs)?;
        Ok(Self {
            config,
            secret,
            http,
        })
    }

    fn build_request_body(&self, req: &TurnRequest) -> Value {
        let mut system_parts: Vec<&str> = Vec::new();
        let mut msgs: Vec<Value> = Vec::new();

        for m in &req.messages {
            match m.role {
                ChatRole::System => system_parts.push(&m.content),
                ChatRole::User => msgs.push(json!({ "role": "user", "content": m.content })),
                ChatRole::Assistant => {
                    if m.tool_calls.is_empty() {
                        msgs.push(json!({ "role": "assistant", "content": m.content }));
                    } else {
                        let mut blocks: Vec<Value> = Vec::new();
                        if !m.content.is_empty() {
                            blocks.push(json!({ "type": "text", "text": m.content }));
                        }
                        for tc in &m.tool_calls {
                            let parsed_input: Value = serde_json::from_str(&tc.arguments_json)
                                .unwrap_or_else(|_| json!({}));
                            blocks.push(json!({
                                "type": "tool_use",
                                "id": tc.id,
                                "name": tc.name,
                                "input": parsed_input,
                            }));
                        }
                        msgs.push(json!({ "role": "assistant", "content": blocks }));
                    }
                }
                ChatRole::Tool => {
                    // Anthropic requires tool_result blocks inside a `user` message
                    let block = json!({
                        "type": "tool_result",
                        "tool_use_id": m.tool_call_id.as_deref().unwrap_or(""),
                        "content": m.content,
                    });
                    // Merge adjacent tool_result blocks into one user turn if previous was tool_result user
                    let can_merge = msgs
                        .last()
                        .and_then(|prev| {
                            if prev.get("role").and_then(|r| r.as_str()) == Some("user") {
                                prev.get("content").and_then(|c| c.as_array()).map(|a| {
                                    a.first()
                                        .and_then(|b| b.get("type"))
                                        .and_then(|t| t.as_str())
                                        == Some("tool_result")
                                })
                            } else {
                                None
                            }
                        })
                        .unwrap_or(false);
                    if can_merge {
                        if let Some(arr) = msgs
                            .last_mut()
                            .and_then(|p| p.get_mut("content"))
                            .and_then(|c| c.as_array_mut())
                        {
                            arr.push(block);
                        }
                    } else {
                        msgs.push(json!({ "role": "user", "content": [block] }));
                    }
                }
            }
        }

        // F8-01: `max_tokens` is mandatory on Anthropic Messages API
        let max_tokens = req
            .max_tokens
            .or(self.config.max_tokens)
            .unwrap_or(DEFAULT_ANTHROPIC_MAX_TOKENS);
        let mut body = json!({
            "model": self.config.model,
            "max_tokens": max_tokens,
            "messages": msgs,
            "stream": true,
        });
        if !system_parts.is_empty() {
            body["system"] = json!(system_parts.join("\n\n"));
        }
        if !req.tools.is_empty() {
            let tools: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "input_schema": t.input_schema,
                    })
                })
                .collect();
            body["tools"] = Value::Array(tools);
        }
        body
    }
}

impl Provider for AnthropicProvider {
    fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn stream_turn<'a>(
        &'a self,
        req: &'a TurnRequest,
        delta_tx: Option<mpsc::UnboundedSender<StreamDelta>>,
        cancel: Arc<AtomicBool>,
    ) -> BoxFuture<'a, Result<TurnResponse, ProviderError>> {
        Box::pin(async move {
            if cancel.load(Ordering::SeqCst) {
                return Err(ProviderError::Cancelled);
            }
            let url = self.config.resolved_endpoint_url()?;
            let body = self.build_request_body(req);

            let resp = self
                .http
                .post(&url)
                .header("x-api-key", self.secret.expose())
                .header("anthropic-version", ANTHROPIC_API_VERSION)
                .json(&body)
                .send()
                .await
                .map_err(|e| {
                    if e.is_timeout() {
                        ProviderError::Timeout
                    } else {
                        ProviderError::Http(e.to_string())
                    }
                })?;

            let status = resp.status().as_u16();
            if !(200..300).contains(&status) {
                let err_body = resp.text().await.unwrap_or_default();
                return Err(ProviderError::ApiStatus {
                    status,
                    body: scrub_secret_from_error(&err_body, &self.secret),
                });
            }

            let mut stream = resp.bytes_stream();
            let mut buffer = String::new();
            let mut full_text = String::new();
            let mut tool_acc: BTreeMap<usize, ToolCallRequest> = BTreeMap::new();
            let mut stop_reason: Option<String> = None;

            while let Some(chunk_res) = stream.next().await {
                if cancel.load(Ordering::SeqCst) {
                    return Err(ProviderError::Cancelled);
                }
                let chunk = chunk_res.map_err(|e| ProviderError::Http(e.to_string()))?;
                buffer.push_str(&String::from_utf8_lossy(&chunk));

                while let Some(nl_pos) = buffer.find('\n') {
                    let line = buffer[..nl_pos].trim().to_string();
                    buffer.drain(..=nl_pos);
                    if line.is_empty() || line.starts_with(':') || line.starts_with("event:") {
                        continue;
                    }
                    let Some(payload) = line.strip_prefix("data:").map(str::trim) else {
                        continue;
                    };
                    let val: Value = serde_json::from_str(payload)
                        .map_err(|e| ProviderError::Parse(e.to_string()))?;
                    let ev_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    match ev_type {
                        "content_block_start" => {
                            let idx =
                                val.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                            if let Some(cb) = val.get("content_block") {
                                if cb.get("type").and_then(|v| v.as_str()) == Some("tool_use") {
                                    let id = cb
                                        .get("id")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string();
                                    let name = cb
                                        .get("name")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_string();
                                    tool_acc.insert(
                                        idx,
                                        ToolCallRequest {
                                            id: id.clone(),
                                            name: name.clone(),
                                            arguments_json: String::new(),
                                        },
                                    );
                                    if let Some(ref tx) = delta_tx {
                                        let _ = tx.send(StreamDelta::ToolCallStarted { id, name });
                                    }
                                }
                            }
                        }
                        "content_block_delta" => {
                            let idx =
                                val.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                            if let Some(delta) = val.get("delta") {
                                match delta.get("type").and_then(|v| v.as_str()) {
                                    Some("text_delta") => {
                                        if let Some(txt) =
                                            delta.get("text").and_then(|v| v.as_str())
                                        {
                                            full_text.push_str(txt);
                                            if let Some(ref tx) = delta_tx {
                                                let _ = tx.send(StreamDelta::Text(txt.to_string()));
                                            }
                                        }
                                    }
                                    Some("input_json_delta") => {
                                        if let Some(part) =
                                            delta.get("partial_json").and_then(|v| v.as_str())
                                        {
                                            if let Some(entry) = tool_acc.get_mut(&idx) {
                                                entry.arguments_json.push_str(part);
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        "message_delta" => {
                            if let Some(sr) = val
                                .get("delta")
                                .and_then(|d| d.get("stop_reason"))
                                .and_then(|v| v.as_str())
                            {
                                stop_reason = Some(sr.to_string());
                            }
                        }
                        "error" => {
                            let msg = val
                                .get("error")
                                .and_then(|e| e.get("message"))
                                .and_then(|m| m.as_str())
                                .unwrap_or("Anthropic stream error");
                            return Err(ProviderError::ApiStatus {
                                status: 500,
                                body: msg.to_string(),
                            });
                        }
                        _ => {}
                    }
                }
            }

            let tool_calls: Vec<ToolCallRequest> = tool_acc.into_values().collect();
            let est_tokens = ((full_text.len()
                + tool_calls
                    .iter()
                    .map(|t| t.arguments_json.len())
                    .sum::<usize>())
                / 4) as u32;
            Ok(TurnResponse {
                text: full_text,
                tool_calls,
                stop_reason,
                estimated_tokens: est_tokens,
            })
        })
    }

    fn list_models<'a>(&'a self) -> BoxFuture<'a, Result<Vec<String>, ProviderError>> {
        Box::pin(async move {
            let url = self.config.resolved_models_url()?;
            let resp = self
                .http
                .get(&url)
                .header("x-api-key", self.secret.expose())
                .header("anthropic-version", ANTHROPIC_API_VERSION)
                .send()
                .await
                .map_err(|e| ProviderError::Http(e.to_string()))?;
            let status = resp.status().as_u16();
            if !(200..300).contains(&status) {
                let body = resp.text().await.unwrap_or_default();
                return Err(ProviderError::ApiStatus {
                    status,
                    body: scrub_secret_from_error(&body, &self.secret),
                });
            }
            let val: Value = resp
                .json()
                .await
                .map_err(|e| ProviderError::Parse(e.to_string()))?;
            let mut models: Vec<String> = val
                .get("data")
                .and_then(|d| d.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|m| m.get("id").and_then(|v| v.as_str()).map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            models.sort();
            Ok(models)
        })
    }
}

/// Builds the appropriate `Provider` adapter for `config.kind`.
pub fn build_provider(
    config: ProviderConfig,
    secret: ProviderSecret,
) -> Result<Box<dyn Provider>, ProviderError> {
    match config.kind {
        ProviderKind::OpenAi => Ok(Box::new(OpenAiProvider::new(config, secret)?)),
        ProviderKind::Anthropic => Ok(Box::new(AnthropicProvider::new(config, secret)?)),
    }
}

/// F8-03: Verifies authentication (GET /models bila tersedia), SSE
/// streaming, and one trial tool call. Hanya dipanggil saat pengguna
/// menekan tombol tes; tidak ada isi chat yang dikirim, hanya probe kecil.
/// If the model responds with text only (no tool calling), returns `supports_tools = false` ("chat saja").
pub async fn test_provider_connection(
    provider: &dyn Provider,
) -> Result<ConnectionCheckReport, ProviderError> {
    let endpoint_url = provider.config().resolved_endpoint_url()?;
    // 1) GET /models: cek autentikasi + keberadaan model tanpa biaya token
    //    chat. Provider tanpa endpoint /models (404/405) lanjut ke probe
    //    chat; galat auth (401/403) langsung dilaporkan apa adanya.
    let models_note = match provider.list_models().await {
        Ok(models) => {
            let wanted = provider.config().model.trim();
            if models.iter().any(|m| m == wanted) {
                Some(format!(
                    "GET /models OK ({} model, '{wanted}' tersedia).",
                    models.len()
                ))
            } else if models.is_empty() {
                Some("GET /models OK (daftar model kosong).".to_string())
            } else {
                Some(format!(
                    "GET /models OK ({} model), tetapi '{wanted}' tidak terlihat di daftar; periksa nama model.",
                    models.len()
                ))
            }
        }
        Err(ProviderError::ApiStatus { status: 404 | 405, .. }) => {
            Some("Endpoint /models tidak tersedia di provider ini; lanjut probe chat.".to_string())
        }
        Err(e) => return Err(e),
    };
    // 2) Probe chat completion kecil untuk streaming + tool calling.
    let probe_tool = ToolDefinition {
        name: "ping_probe".to_string(),
        description: "Test tool calling capability. Always call this tool with {\"ok\": true}."
            .to_string(),
        input_schema: json!({
            "type": "object",
            "properties": { "ok": { "type": "boolean" } },
            "required": ["ok"]
        }),
    };
    let req = TurnRequest {
        messages: vec![ChatMessage::user(
            "Uji koneksi: panggil tool ping_probe dengan {\"ok\": true} jika mendukung tool calling, atau balas 'OK'.",
        )],
        tools: vec![probe_tool],
        max_tokens: Some(64),
    };
    let (tx, mut rx) = mpsc::unbounded_channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let turn = provider.stream_turn(&req, Some(tx), cancel).await?;
    let mut got_stream_event = false;
    while rx.try_recv().is_ok() {
        got_stream_event = true;
    }
    let supports_tools = !turn.tool_calls.is_empty();
    let streaming_ok = got_stream_event || !turn.text.is_empty() || supports_tools;
    let probe_message = if supports_tools {
        "Terhubung penuh (autentikasi, streaming, dan tool calling berfungsi)."
    } else {
        "Terhubung dalam mode chat saja (model tidak memanggil tool pada uji coba)."
    };
    let message = match models_note {
        Some(note) => format!("{note} {probe_message}"),
        None => probe_message.to_string(),
    };
    Ok(ConnectionCheckReport {
        endpoint_url,
        auth_ok: true,
        streaming_ok,
        supports_tools,
        message,
    })
}
