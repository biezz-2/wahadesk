use crate::dto::{
    ChatOverviewDto, MessageDto, QrResponseDto, ReplyQuote, SendMediaRequest, SendTextRequest,
    SendTextResponse, SessionSummaryDto, StatusDto, StickerDto, StickerPageDto,
    StickerRefreshDto,
};
use base64::Engine as _;
use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, CONTENT_TYPE};
use reqwest::{Certificate, Client, Response, StatusCode};
use serde::de::DeserializeOwned;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;
use tokio::sync::Semaphore;
use url::Url;
use wahadesk_core::{
    validate_endpoint_url, validate_session_name, Chat, ChatAppStateMutation, CommunitySummary,
    ConnectionKind, ConnectionTestResult, EngineCapabilities, GroupMetadata, Message, PolicyError,
    SecretString, SessionInfo, StatusPostPayload,
};

/// Maximum JSON response size: 5 MB (NFR-06, fixes A6).
pub const MAX_JSON_BODY_BYTES: usize = 5 * 1024 * 1024;
/// Maximum media download/upload size: 25 MB (FR-011, NFR-06).
pub const MAX_MEDIA_BODY_BYTES: usize = 25 * 1024 * 1024;
/// Maximum concurrent HTTP requests per instance: 4 (NFR-06, T8).
pub const MAX_PARALLEL_REQUESTS: usize = 16;
/// Default request timeout: 10 seconds (FR-001).
pub const DEFAULT_TIMEOUT_SECS: u64 = 15;

#[derive(Debug, Error)]
pub enum WahaClientError {
    #[error("Kebijakan endpoint menolak permintaan: {0}")]
    Policy(#[from] PolicyError),
    #[error("Gagal memuat CA kustom: {0}")]
    CustomCa(String),
    #[error("Gagal membangun HTTP client: {0}")]
    Build(String),
    #[error("Respons melebihi batas ukuran yang diizinkan (NFR-06)")]
    ResponseTooLarge,
    #[error("Redirect ditolak oleh kebijakan keamanan (FR-002)")]
    RedirectBlocked,
    #[error("401 Unauthorized: API key tidak valid")]
    Unauthorized,
    #[error("403 Forbidden: scope API key tidak mengizinkan aksi ini")]
    Forbidden,
    #[error("429 Too Many Requests: batas rate server tercapai")]
    RateLimited,
    #[error("Timeout jaringan")]
    Timeout,
    #[error("Galat TLS/sertifikat: {0}")]
    Tls(String),
    #[error("Galat HTTP {status}: {message}")]
    HttpStatus { status: u16, message: String },
    #[error("Galat jaringan: {0}")]
    Network(String),
    #[error("Gagal mengurai respons JSON WAHA: {0}")]
    Decode(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendOutcome {
    Sent { message_id: Option<String> },
    AmbiguousTimeout,
    ReadOnly403,
}

#[derive(Debug, Clone)]
pub struct DownloadedMedia {
    pub bytes: Vec<u8>,
    pub content_type: String,
    pub local_path: Option<String>,
    pub filename: Option<String>,
}

/// Engine/WAHA mengembalikan `{"error":"..."}`; tampilkan pesannya saja,
/// bukan JSON mentah, ke pengguna.
fn extract_http_error_message(body: &str) -> String {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(body.trim()) {
        if let Some(msg) = value.get("error").and_then(|v| v.as_str()) {
            if !msg.trim().is_empty() {
                return msg.chars().take(300).collect();
            }
        }
    }
    body.chars().take(200).collect()
}

#[derive(Clone)]
pub struct WahaClient {
    base_url: Url,
    http: Client,
    api_key: SecretString,
    limiter: Arc<Semaphore>,
}

impl std::fmt::Debug for WahaClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WahaClient")
            .field("base_url", &self.base_url.as_str())
            .field("api_key", &self.api_key)
            .finish()
    }
}

impl WahaClient {
    pub fn new(
        base_url: &str,
        mode: ConnectionKind,
        api_key: String,
        custom_ca_pem_path: Option<&Path>,
    ) -> Result<Self, WahaClientError> {
        let validated_url = validate_endpoint_url(base_url, mode)?;

        let mut builder = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(DEFAULT_TIMEOUT_SECS))
            .connect_timeout(Duration::from_secs(5))
            .user_agent("WahaDesk/0.3");

        if let Some(ca_path) = custom_ca_pem_path {
            let pem_bytes = std::fs::read(ca_path)
                .map_err(|e| WahaClientError::CustomCa(format!("tidak dapat membaca CA: {e}")))?;
            let cert = Certificate::from_pem(&pem_bytes)
                .map_err(|e| WahaClientError::CustomCa(format!("PEM tidak valid: {e}")))?;
            builder = builder.add_root_certificate(cert);
        }

        let http = builder
            .build()
            .map_err(|e| WahaClientError::Build(e.to_string()))?;

        Ok(Self {
            base_url: validated_url,
            http,
            api_key: SecretString::new(api_key),
            limiter: Arc::new(Semaphore::new(MAX_PARALLEL_REQUESTS)),
        })
    }

    pub fn base_url(&self) -> &Url {
        &self.base_url
    }

    fn auth_headers(&self) -> Result<HeaderMap, WahaClientError> {
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        let key_val = HeaderValue::from_str(self.api_key.expose_secret()).map_err(|_| {
            WahaClientError::Build("API key mengandung karakter header tidak valid".into())
        })?;
        headers.insert("X-Api-Key", key_val);
        Ok(headers)
    }

    fn build_url(
        &self,
        segments: &[&str],
        query: &[(&str, String)],
    ) -> Result<Url, WahaClientError> {
        let mut url = self.base_url.clone();
        {
            let mut path = url.path_segments_mut().map_err(|_| {
                WahaClientError::Build("Base URL tidak mendukung path segments".into())
            })?;
            path.pop_if_empty();
            for seg in segments {
                path.push(seg);
            }
        }
        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (k, v) in query {
                pairs.append_pair(k, v);
            }
        }
        Ok(url)
    }

    async fn read_bounded_bytes(
        &self,
        resp: Response,
        max_bytes: usize,
    ) -> Result<(Vec<u8>, HeaderMap), WahaClientError> {
        let status = resp.status();
        if status.is_redirection() {
            return Err(WahaClientError::RedirectBlocked);
        }
        if status == StatusCode::UNAUTHORIZED {
            return Err(WahaClientError::Unauthorized);
        }
        if status == StatusCode::FORBIDDEN {
            return Err(WahaClientError::Forbidden);
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(WahaClientError::RateLimited);
        }

        if let Some(len) = resp.content_length() {
            if len as usize > max_bytes {
                return Err(WahaClientError::ResponseTooLarge);
            }
        }

        let headers = resp.headers().clone();
        let mut buf = Vec::new();
        let mut stream = resp.bytes_stream();
        while let Some(chunk_res) = stream.next().await {
            let chunk = chunk_res.map_err(map_reqwest_error)?;
            if buf.len().saturating_add(chunk.len()) > max_bytes {
                return Err(WahaClientError::ResponseTooLarge);
            }
            buf.extend_from_slice(&chunk);
        }

        if !status.is_success() {
            let snippet = extract_http_error_message(&String::from_utf8_lossy(&buf));
            return Err(WahaClientError::HttpStatus {
                status: status.as_u16(),
                message: snippet,
            });
        }

        Ok((buf, headers))
    }

    async fn read_bounded_json<T: DeserializeOwned>(
        &self,
        resp: Response,
    ) -> Result<T, WahaClientError> {
        let (buf, _) = self.read_bounded_bytes(resp, MAX_JSON_BODY_BYTES).await?;
        serde_json::from_slice(&buf).map_err(|e| WahaClientError::Decode(e.to_string()))
    }

    pub async fn test_connection(&self) -> ConnectionTestResult {
        match self.list_sessions(true).await {
            Ok(sessions) => ConnectionTestResult::Ok {
                session_count: sessions.len(),
            },
            Err(WahaClientError::Policy(e)) => ConnectionTestResult::InvalidUrl(e.to_string()),
            Err(WahaClientError::Tls(e)) => ConnectionTestResult::TlsFailed(e),
            Err(WahaClientError::Unauthorized) => ConnectionTestResult::Unauthorized401,
            Err(WahaClientError::Forbidden) => ConnectionTestResult::Forbidden403,
            Err(WahaClientError::Timeout) => ConnectionTestResult::Timeout,
            Err(e) => ConnectionTestResult::Other(e.to_string()),
        }
    }

    pub async fn list_sessions(
        &self,
        include_stopped: bool,
    ) -> Result<Vec<SessionInfo>, WahaClientError> {
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let query = if include_stopped {
            vec![("all", "true".to_string())]
        } else {
            vec![]
        };
        let url = self.build_url(&["api", "sessions"], &query)?;
        let resp = self
            .http
            .get(url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let dtos: Vec<SessionSummaryDto> = self.read_bounded_json(resp).await?;
        Ok(dtos
            .into_iter()
            .map(SessionSummaryDto::into_domain)
            .collect())
    }

    /// Creates a new session (H1 multi-account support).
    pub async fn create_session(&self, name: &str) -> Result<(), WahaClientError> {
        let name = validate_session_name(name)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(&["api", "sessions"], &[])?;
        let resp = self
            .http
            .post(url)
            .headers(self.auth_headers()?)
            .json(&serde_json::json!({ "name": name }))
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let _ = self.read_bounded_bytes(resp, MAX_JSON_BODY_BYTES).await?;
        Ok(())
    }

    pub async fn logout_session(&self, session: &str) -> Result<(), WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(&["api", "sessions", session, "logout"], &[])?;
        let resp = self
            .http
            .post(url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let _ = self.read_bounded_bytes(resp, MAX_JSON_BODY_BYTES).await?;
        Ok(())
    }

    pub async fn delete_session(&self, session: &str) -> Result<(), WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(&["api", "sessions", session], &[])?;
        let resp = self
            .http
            .delete(url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let _ = self.read_bounded_bytes(resp, MAX_JSON_BODY_BYTES).await?;
        Ok(())
    }

    pub async fn get_qr(&self, session: &str) -> Result<String, WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(&["api", session, "auth", "qr"], &[("format", "raw".into())])?;
        let resp = self
            .http
            .get(url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let qr: QrResponseDto = self.read_bounded_json(resp).await?;
        qr.value
            .or(qr.data)
            .ok_or_else(|| WahaClientError::Decode("QR payload kosong dari WAHA".into()))
    }

    pub async fn list_chats(
        &self,
        account_id: &str,
        session: &str,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<Chat>, WahaClientError> {
        self.list_chats_page(account_id, session, limit, offset, None)
            .await
    }

    /// Overview satu halaman; `filter` = "archived" | "channel" |
    /// "all" (issue 3) agar halaman Arsip/Channel memuat subset-nya
    /// sendiri dan tidak terdorong jendela 200 chat teratas.
    pub async fn list_chats_page(
        &self,
        account_id: &str,
        session: &str,
        limit: usize,
        offset: usize,
        filter: Option<&str>,
    ) -> Result<Vec<Chat>, WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let capped = limit.clamp(1, 200);
        let mut query = vec![
            ("limit", capped.to_string()),
            ("offset", offset.to_string()),
        ];
        if let Some(f) = filter {
            query.push(("filter", f.to_string()));
        }
        let url = self.build_url(&["api", session, "chats", "overview"], &query)?;
        let resp = self
            .http
            .get(url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let dtos: Vec<ChatOverviewDto> = self.read_bounded_json(resp).await?;
        Ok(dtos
            .into_iter()
            .map(|d| d.into_domain(account_id))
            .collect())
    }

    pub async fn list_messages(
        &self,
        account_id: &str,
        session: &str,
        chat_id: &str,
        limit: usize,
        since_ts: Option<i64>,
    ) -> Result<Vec<Message>, WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let capped = limit.clamp(1, 50);
        let mut query = vec![("limit", capped.to_string())];
        if let Some(ts) = since_ts {
            query.push(("filter.timestamp.gte", ts.to_string()));
        }
        let url = self.build_url(&["api", session, "chats", chat_id, "messages"], &query)?;
        let resp = self
            .http
            .get(url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let dtos: Vec<MessageDto> = self.read_bounded_json(resp).await?;
        Ok(dtos
            .into_iter()
            .map(|d| d.into_domain(account_id, chat_id))
            .collect())
    }

    pub async fn download_avatar(
        &self,
        session: &str,
        chat_id: &str,
    ) -> Result<Vec<u8>, WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(&["api", session, "avatar", chat_id], &[])?;
        let resp = self
            .http
            .get(url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let (bytes, _) = self.read_bounded_bytes(resp, 2 * 1024 * 1024).await?;
        Ok(bytes)
    }

    pub async fn download_media(
        &self,
        session: &str,
        message_id: &str,
        thumb_only: bool,
    ) -> Result<DownloadedMedia, WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let query = if thumb_only {
            vec![("thumb", "1".to_string())]
        } else {
            vec![]
        };
        let url = self.build_url(&["api", session, "media", message_id], &query)?;
        // Unduh penuh bisa menunggu engine mengambil media dari server
        // WhatsApp (batas engine 25 detik) + transfer; timeout umum 15
        // detik membuat video besar selalu gagal duluan di client.
        let resp = self
            .http
            .get(url)
            .headers(self.auth_headers()?)
            .timeout(Duration::from_secs(if thumb_only { 30 } else { 90 }))
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let (bytes, headers) = self.read_bounded_bytes(resp, MAX_MEDIA_BODY_BYTES).await?;
        let content_type = headers
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_string();
        let local_path = headers
            .get("x-media-local-path")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let filename = headers
            .get("x-media-filename")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        Ok(DownloadedMedia {
            bytes,
            content_type,
            local_path,
            filename,
        })
    }

    pub async fn list_statuses(&self, session: &str) -> Result<Vec<StatusDto>, WahaClientError> {
        self.list_statuses_page(session, 100, 0).await
    }

    /// Status satu halaman (engine memfilter < 24 jam); worker
    /// memaginasi sampai halaman pendek agar tidak ada yang terdorong
    /// cap 100 (issue 3).
    pub async fn list_statuses_page(
        &self,
        session: &str,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<StatusDto>, WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let capped = limit.clamp(1, 200);
        let url = self.build_url(
            &["api", session, "statuses"],
            &[
                ("limit", capped.to_string()),
                ("offset", offset.to_string()),
            ],
        )?;
        let resp = self
            .http
            .get(url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        self.read_bounded_json(resp).await
    }

    /// One page of the synced sticker library (issue 5).
    pub async fn list_stickers_page(
        &self,
        session: &str,
        limit: usize,
        offset: usize,
        category: Option<&str>,
    ) -> Result<StickerPageDto, WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let mut url = self.build_url(&["api", session, "stickers"], &[])?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("limit", &limit.to_string());
            pairs.append_pair("offset", &offset.to_string());
            if let Some(category) = category {
                pairs.append_pair("category", category);
            }
        }
        let resp = self
            .http
            .get(url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let value: serde_json::Value = self.read_bounded_json(resp).await?;
        parse_sticker_page(value)
    }

    /// Every sticker in the library, following pagination. No silent cap.
    pub async fn list_all_stickers(
        &self,
        session: &str,
    ) -> Result<StickerPageDto, WahaClientError> {
        const PAGE: usize = 200;
        let mut merged = StickerPageDto::default();
        let mut offset = 0usize;
        loop {
            let page = self.list_stickers_page(session, PAGE, offset, None).await?;
            let received = page.items.len();
            if offset == 0 {
                merged.packs = page.packs.clone();
                merged.counts = page.counts.clone();
                merged.total = page.total;
            }
            merged.items.extend(page.items);
            offset += received;
            if !page.has_more || received == 0 {
                break;
            }
            if merged.total > 0 && offset >= merged.total {
                break;
            }
        }
        merged.limit = merged.items.len();
        merged.offset = 0;
        merged.has_more = false;
        if merged.total == 0 {
            merged.total = merged.items.len();
        }
        if merged.counts.total == 0 {
            merged.counts.total = merged.total;
            merged.counts.recent = merged.items.iter().filter(|i| i.is_recent).count();
            merged.counts.favorite = merged.items.iter().filter(|i| i.is_favorite).count();
            merged.counts.packs = merged.packs.len();
            merged.counts.failed = merged.items.iter().filter(|i| i.state == "failed").count();
            merged.counts.pending = merged.items.iter().filter(|i| i.state == "pending").count();
        }
        Ok(merged)
    }

    pub async fn list_stickers(&self, session: &str) -> Result<Vec<StickerDto>, WahaClientError> {
        Ok(self.list_all_stickers(session).await?.items)
    }

    /// Starts engine background sticker refresh; completion arrives as
    /// the `stickers.updated` WebSocket event.
    pub async fn refresh_stickers(
        &self,
        session: &str,
    ) -> Result<StickerRefreshDto, WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(&["api", session, "stickers", "refresh"], &[])?;
        let resp = self
            .http
            .post(url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        self.read_bounded_json(resp).await
    }

    pub async fn download_sticker(&self, sha256: &str) -> Result<Vec<u8>, WahaClientError> {
        if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(WahaClientError::Build(
                "Hash stiker tidak valid (harus SHA-256 hex).".into(),
            ));
        }
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(&["api", "stickers", sha256], &[])?;
        let resp = self
            .http
            .get(url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let (bytes, _) = self.read_bounded_bytes(resp, MAX_MEDIA_BODY_BYTES).await?;
        Ok(bytes)
    }

    pub async fn send_text(
        &self,
        session: &str,
        chat_id: &str,
        text: &str,
    ) -> Result<SendOutcome, WahaClientError> {
        self.send_text_with_reply(session, chat_id, text, None)
            .await
    }

    pub async fn send_text_with_reply(
        &self,
        session: &str,
        chat_id: &str,
        text: &str,
        reply: Option<ReplyQuote<'_>>,
    ) -> Result<SendOutcome, WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(&["api", "sendText"], &[])?;
        let payload = SendTextRequest {
            session,
            chat_id,
            text,
            reply_to_id: reply.map(|r| r.message_id),
            reply_to_sender: reply.and_then(|r| r.participant_jid),
            reply_to_sender_name: reply.map(|r| r.display_name),
            reply_to_body: reply.map(|r| r.quoted_body),
            reply_to_type: reply.map(|r| r.quoted_type),
            reply_to_caption: reply.and_then(|r| r.quoted_caption),
            reply_to_file_name: reply.and_then(|r| r.file_name),
            reply_to_mime_type: reply.and_then(|r| r.mime_type),
            reply_to_duration_s: reply.and_then(|r| r.duration_s),
        };
        let resp = match self
            .http
            .post(url)
            .headers(self.auth_headers()?)
            .json(&payload)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) if e.is_timeout() => return Ok(SendOutcome::AmbiguousTimeout),
            Err(e) => return Err(map_reqwest_error(e)),
        };

        if resp.status() == StatusCode::FORBIDDEN {
            return Ok(SendOutcome::ReadOnly403);
        }

        let parsed: SendTextResponse = self.read_bounded_json(resp).await?;
        Ok(SendOutcome::Sent {
            message_id: parsed.id,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn send_media(
        &self,
        session: &str,
        chat_id: &str,
        kind: &str,
        filename: &str,
        mimetype: &str,
        raw_bytes: &[u8],
        caption: &str,
    ) -> Result<(Option<String>, Option<String>), WahaClientError> {
        let session = validate_session_name(session)?;
        if raw_bytes.len() > MAX_MEDIA_BODY_BYTES {
            return Err(WahaClientError::ResponseTooLarge);
        }
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(&["api", "sendMedia"], &[])?;
        let payload = SendMediaRequest {
            session,
            chat_id,
            kind,
            filename,
            mimetype,
            data_base64: base64::engine::general_purpose::STANDARD.encode(raw_bytes),
            caption,
        };
        let resp = self
            .http
            .post(url)
            .headers(self.auth_headers()?)
            .json(&payload)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let parsed: SendTextResponse = self.read_bounded_json(resp).await?;
        Ok((parsed.id, parsed.media_ref))
    }
    async fn send_json(
        &self,
        method: reqwest::Method,
        segments: &[&str],
        body: Option<serde_json::Value>,
    ) -> Result<Vec<u8>, WahaClientError> {
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(segments, &[])?;
        let mut req = self.http.request(method, url).headers(self.auth_headers()?);
        if let Some(body) = body {
            req = req.json(&body);
        }
        let resp = req.send().await.map_err(map_reqwest_error)?;
        let (buf, _) = self.read_bounded_bytes(resp, MAX_JSON_BODY_BYTES).await?;
        Ok(buf)
    }

    /// Reaksi: WAHA Remote resmi `PUT /api/reaction`
    /// `{session, messageId, reaction}` (docs how-to/send-messages,
    /// "Reaction API uses PUT, not POST"); embedded Go kustom tetap
    /// `POST /api/react {emoji, senderJid}`.
    pub async fn send_reaction(
        &self,
        session: &str,
        chat_id: &str,
        message_id: &str,
        sender_jid: Option<&str>,
        emoji: &str,
        remote_waha: bool,
    ) -> Result<(), WahaClientError> {
        let session = validate_session_name(session)?;
        if remote_waha {
            self.send_json(
                reqwest::Method::PUT,
                &["api", "reaction"],
                Some(serde_json::json!({
                    "session": session,
                    "messageId": message_id,
                    "reaction": emoji,
                })),
            )
            .await?;
        } else {
            self.send_json(
                reqwest::Method::POST,
                &["api", "react"],
                Some(serde_json::json!({
                    "session": session,
                    "chatId": chat_id,
                    "messageId": message_id,
                    "senderJid": sender_jid.unwrap_or(""),
                    "emoji": emoji,
                })),
            )
            .await?;
        }
        Ok(())
    }

    /// Presence sendiri: `POST /api/{session}/presence`
    /// `{presence: "online"|"offline"}` tanpa chatId
    /// (docs waha.devlike.pro/docs/how-to/presence/).
    pub async fn set_own_presence(
        &self,
        session: &str,
        presence: &str,
    ) -> Result<(), WahaClientError> {
        let session = validate_session_name(session)?;
        self.send_json(
            reqwest::Method::POST,
            &["api", session, "presence"],
            Some(serde_json::json!({ "presence": presence })),
        )
        .await?;
        Ok(())
    }

    /// `POST /api/{session}/presence/{chatId}/subscribe` agar event
    /// `presence.update` untuk chat ini dikirim engine.
    pub async fn subscribe_presence(
        &self,
        session: &str,
        chat_id: &str,
    ) -> Result<(), WahaClientError> {
        let session = validate_session_name(session)?;
        self.send_json(
            reqwest::Method::POST,
            &["api", session, "presence", chat_id, "subscribe"],
            Some(serde_json::json!({})),
        )
        .await?;
        Ok(())
    }

    /// `GET /api/{session}/presence/{chatId}` -> presence nyata saat ini.
    pub async fn get_presence(
        &self,
        session: &str,
        chat_id: &str,
    ) -> Result<Vec<wahadesk_core::ChatPresence>, WahaClientError> {
        let session = validate_session_name(session)?;
        let buf = self
            .send_json(
                reqwest::Method::GET,
                &["api", session, "presence", chat_id],
                None,
            )
            .await?;
        let body: serde_json::Value =
            serde_json::from_slice(&buf).map_err(|e| WahaClientError::Decode(e.to_string()))?;
        Ok(crate::dto::parse_presence_response(
            chat_id,
            &body,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0),
        ))
    }

    /// Indikator mengetik: `POST /api/startTyping|stopTyping`
    /// `{session, chatId}` (docs how-to/presence & send-messages).
    /// Kegagalan di embedded kustom ditelan pemanggil (tidak dipalsukan).
    pub async fn set_typing(
        &self,
        session: &str,
        chat_id: &str,
        typing: bool,
    ) -> Result<(), WahaClientError> {
        let session = validate_session_name(session)?;
        let endpoint = if typing { "startTyping" } else { "stopTyping" };
        self.send_json(
            reqwest::Method::POST,
            &["api", endpoint],
            Some(serde_json::json!({ "session": session, "chatId": chat_id })),
        )
        .await?;
        Ok(())
    }

    /// Arsip WAHA Remote resmi: `POST /api/{session}/chats/{chatId}/archive`
    /// atau `.../unarchive` (docs how-to/chats). Pin/mute chat tidak ada
    /// di WAHA resmi sehingga tidak ada metode semacam itu di sini.
    pub async fn set_chat_archived_remote(
        &self,
        session: &str,
        chat_id: &str,
        archived: bool,
    ) -> Result<(), WahaClientError> {
        let session = validate_session_name(session)?;
        let action = if archived { "archive" } else { "unarchive" };
        self.send_json(
            reqwest::Method::POST,
            &["api", session, "chats", chat_id, action],
            Some(serde_json::json!({})),
        )
        .await?;
        Ok(())
    }

    /// Hapus untuk semua: `DELETE /api/{session}/chats/{chatId}/messages/{messageId}`
    /// (docs how-to/send-messages).
    pub async fn delete_message_for_everyone(
        &self,
        session: &str,
        chat_id: &str,
        message_id: &str,
    ) -> Result<(), WahaClientError> {
        let session = validate_session_name(session)?;
        self.send_json(
            reqwest::Method::DELETE,
            &["api", session, "chats", chat_id, "messages", message_id],
            None,
        )
        .await?;
        Ok(())
    }

    /// Edit pesan sendiri: `PUT /api/{session}/chats/{chatId}/messages/{messageId}`
    /// `{text}` (WAHA resmi & embedded sama).
    pub async fn edit_message(
        &self,
        session: &str,
        chat_id: &str,
        message_id: &str,
        text: &str,
    ) -> Result<(), WahaClientError> {
        let session = validate_session_name(session)?;
        self.send_json(
            reqwest::Method::PUT,
            &["api", session, "chats", chat_id, "messages", message_id],
            Some(serde_json::json!({ "text": text })),
        )
        .await?;
        Ok(())
    }

    /// Hapus untuk saya: hanya embedded (app-state deleteMessageForMe).
    /// WAHA Remote tidak punya endpoint resmi untuk ini.
    pub async fn delete_message_for_me(
        &self,
        session: &str,
        chat_id: &str,
        message_id: &str,
        remote_waha: bool,
    ) -> Result<(), WahaClientError> {
        if remote_waha {
            return Err(WahaClientError::Build(
                "Hapus untuk saya tidak tersedia di WAHA Remote (tidak ada endpoint resmi); gunakan Sembunyikan di sini untuk komputer ini saja.".into(),
            ));
        }
        let session = validate_session_name(session)?;
        self.send_json(
            reqwest::Method::POST,
            &["api", session, "chats", chat_id, "messages", message_id, "delete-for-me"],
            Some(serde_json::json!({})),
        )
        .await?;
        Ok(())
    }

    /// Teruskan asli. Remote: `POST /api/forwardMessage`
    /// `{session, chatId tujuan, messageId: "false_<chatId>_<id>"}` —
    /// dukungan antar-engine WAHA tidak merata, galat diteruskan jujur.
    /// Embedded: rekonstruksi proto dari cache engine.
    #[allow(clippy::too_many_arguments)]
    pub async fn forward_message(
        &self,
        session: &str,
        dest_chat_id: &str,
        source_chat_id: &str,
        message_id: &str,
        from_me: bool,
        remote_waha: bool,
    ) -> Result<Option<String>, WahaClientError> {
        let session = validate_session_name(session)?;
        let buf = if remote_waha {
            let full_id = format!(
                "{}_{}_{}",
                if from_me { "true" } else { "false" },
                source_chat_id,
                message_id
            );
            self.send_json(
                reqwest::Method::POST,
                &["api", "forwardMessage"],
                Some(serde_json::json!({
                    "session": session,
                    "chatId": dest_chat_id,
                    "messageId": full_id,
                })),
            )
            .await?
        } else {
            self.send_json(
                reqwest::Method::POST,
                &["api", session, "forwardMessage"],
                Some(serde_json::json!({
                    "chatId": dest_chat_id,
                    "sourceChatId": source_chat_id,
                    "messageId": message_id,
                })),
            )
            .await?
        };
        Ok(parse_sent_id(&buf))
    }

    /// Semat/lepas semat pesan di chat:
    /// `POST .../messages/{id}/pin|unpin` `{duration}` (detik).
    pub async fn pin_message(
        &self,
        session: &str,
        chat_id: &str,
        message_id: &str,
        duration_secs: Option<i64>,
    ) -> Result<(), WahaClientError> {
        let session = validate_session_name(session)?;
        let action = if duration_secs.is_some() { "pin" } else { "unpin" };
        self.send_json(
            reqwest::Method::POST,
            &["api", session, "chats", chat_id, "messages", message_id, action],
            Some(serde_json::json!({ "duration": duration_secs.unwrap_or(0) })),
        )
        .await?;
        Ok(())
    }

    pub async fn send_poll(
        &self,
        session: &str,
        chat_id: &str,
        name: &str,
        options: &[String],
        multiple_answers: bool,
        remote_waha: bool,
    ) -> Result<Option<String>, WahaClientError> {
        let session = validate_session_name(session)?;
        let poll = serde_json::json!({
            "name": name,
            "options": options,
            "multipleAnswers": multiple_answers,
        });
        let buf = if remote_waha {
            self.send_json(
                reqwest::Method::POST,
                &["api", "sendPoll"],
                Some(serde_json::json!({ "session": session, "chatId": chat_id, "poll": poll })),
            )
            .await?
        } else {
            self.send_json(
                reqwest::Method::POST,
                &["api", session, "sendPoll"],
                Some(serde_json::json!({ "chatId": chat_id, "poll": poll })),
            )
            .await?
        };
        Ok(parse_sent_id(&buf))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn send_location(
        &self,
        session: &str,
        chat_id: &str,
        latitude: f64,
        longitude: f64,
        title: &str,
        address: &str,
        remote_waha: bool,
    ) -> Result<Option<String>, WahaClientError> {
        let session = validate_session_name(session)?;
        let buf = if remote_waha {
            self.send_json(
                reqwest::Method::POST,
                &["api", "sendLocation"],
                Some(serde_json::json!({
                    "session": session, "chatId": chat_id,
                    "latitude": latitude, "longitude": longitude,
                    "title": title,
                })),
            )
            .await?
        } else {
            self.send_json(
                reqwest::Method::POST,
                &["api", session, "sendLocation"],
                Some(serde_json::json!({
                    "chatId": chat_id,
                    "latitude": latitude, "longitude": longitude,
                    "title": title, "address": address,
                })),
            )
            .await?
        };
        Ok(parse_sent_id(&buf))
    }

    pub async fn send_contact_vcard(
        &self,
        session: &str,
        chat_id: &str,
        full_name: &str,
        phone_number: &str,
        remote_waha: bool,
    ) -> Result<Option<String>, WahaClientError> {
        let session = validate_session_name(session)?;
        let contacts = serde_json::json!([{
            "fullName": full_name,
            "phoneNumber": phone_number,
        }]);
        let buf = if remote_waha {
            self.send_json(
                reqwest::Method::POST,
                &["api", "sendContactVcard"],
                Some(serde_json::json!({
                    "session": session, "chatId": chat_id, "contacts": contacts,
                })),
            )
            .await?
        } else {
            self.send_json(
                reqwest::Method::POST,
                &["api", session, "sendContactVcard"],
                Some(serde_json::json!({ "chatId": chat_id, "contacts": contacts })),
            )
            .await?
        };
        Ok(parse_sent_id(&buf))
    }

    /// Probes `/api/capabilities` on the target engine. WAHA Remote memakai
    /// fallback resmi; probe embedded yang gagal -> `limited_unknown()`
    /// (terbatas), BUKAN klaim optimistis embedded_go.
    pub async fn fetch_capabilities(&self, is_remote: bool) -> EngineCapabilities {
        if is_remote {
            return EngineCapabilities::remote_waha_fallback();
        }
        let Ok(_permit) = self.limiter.acquire().await else {
            return EngineCapabilities::limited_unknown();
        };
        let Ok(url) = self.build_url(&["api", "capabilities"], &[]) else {
            return EngineCapabilities::limited_unknown();
        };
        let Ok(headers) = self.auth_headers() else {
            return EngineCapabilities::limited_unknown();
        };
        match self.http.get(url).headers(headers).send().await {
            Ok(resp) => self
                .read_bounded_json::<EngineCapabilities>(resp)
                .await
                .unwrap_or_else(|_| EngineCapabilities::limited_unknown()),
            Err(_) => EngineCapabilities::limited_unknown(),
        }
    }

    pub async fn get_group_info(
        &self,
        session: &str,
        group_jid: &str,
    ) -> Result<GroupMetadata, WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(&["api", session, "groups", group_jid, "info"], &[])?;
        let resp = self
            .http
            .get(url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        self.read_bounded_json(resp).await
    }

    pub async fn list_communities(
        &self,
        session: &str,
    ) -> Result<Vec<CommunitySummary>, WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(&["api", session, "communities"], &[])?;
        let resp = self
            .http
            .get(url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        self.read_bounded_json(resp).await
    }

    pub async fn leave_group(&self, session: &str, group_jid: &str) -> Result<(), WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(&["api", session, "groups", group_jid, "leave"], &[])?;
        let resp = self
            .http
            .post(url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let _ = self.read_bounded_bytes(resp, MAX_JSON_BODY_BYTES).await?;
        Ok(())
    }

    pub async fn post_status(
        &self,
        session: &str,
        payload: &StatusPostPayload,
    ) -> Result<String, WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(&["api", session, "statuses"], &[])?;
        let resp = self
            .http
            .post(url)
            .headers(self.auth_headers()?)
            .json(payload)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let parsed: SendTextResponse = self.read_bounded_json(resp).await?;
        Ok(parsed.id.unwrap_or_default())
    }

    /// Read receipt WAHA resmi: tandai seluruh pesan chat dibaca.
    /// POST /api/{session}/chats/{chatId}/messages/read
    /// (docs waha.devlike.pro/docs/how-to/chats/).
    pub async fn mark_chat_read(
        &self,
        session: &str,
        chat_id: &str,
    ) -> Result<(), WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(&["api", session, "chats", chat_id, "messages", "read"], &[])?;
        let resp = self
            .http
            .post(url)
            .headers(self.auth_headers()?)
            .json(&serde_json::json!({}))
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let _ = self.read_bounded_bytes(resp, MAX_JSON_BODY_BYTES).await?;
        Ok(())
    }

    pub async fn sync_chat_state(
        &self,
        session: &str,
        chat_jid: &str,
        mutation: &ChatAppStateMutation,
    ) -> Result<bool, WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(&["api", session, "chats", chat_jid, "state"], &[])?;
        let resp = self
            .http
            .post(url)
            .headers(self.auth_headers()?)
            .json(mutation)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let val: serde_json::Value = self.read_bounded_json(resp).await?;
        Ok(val.get("synced").and_then(|v| v.as_bool()).unwrap_or(false))
    }
}

fn map_reqwest_error(e: reqwest::Error) -> WahaClientError {
    if e.is_timeout() {
        return WahaClientError::Timeout;
    }
    let msg = e.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("tls")
        || lower.contains("certificate")
        || lower.contains("handshake")
        || lower.contains("rustls")
    {
        WahaClientError::Tls(msg)
    } else {
        WahaClientError::Network(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock_http(response_bytes: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut req_buf = [0u8; 2048];
                let _ = socket.read(&mut req_buf).await;
                let _ = socket.write_all(&response_bytes).await;
                let _ = socket.shutdown().await;
            }
        });
        format!("http://{}", addr)
    }

    #[test]
    fn http_error_message_extracts_engine_json() {
        assert_eq!(
            extract_http_error_message(r#"{"error":"thumbnail tidak tersedia"}"#),
            "thumbnail tidak tersedia"
        );
        assert_eq!(extract_http_error_message("plain failure"), "plain failure");
    }

    #[tokio::test]
    async fn endpoint_policy_case_9_redirect_is_not_followed() {
        let resp = b"HTTP/1.1 302 Found\r\nLocation: https://evil.example.com/steal\r\nContent-Length: 0\r\n\r\n".to_vec();
        let url = spawn_mock_http(resp).await;
        let client =
            WahaClient::new(&url, ConnectionKind::Local, "secret-key".into(), None).unwrap();
        let err = client.list_sessions(true).await.unwrap_err();
        assert!(matches!(err, WahaClientError::RedirectBlocked));
    }

    #[tokio::test]
    async fn oversized_response_above_5mb_is_rejected() {
        let oversized_len = MAX_JSON_BODY_BYTES + 1024;
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {oversized_len}\r\n\r\n"
        );
        let url = spawn_mock_http(header.into_bytes()).await;
        let client =
            WahaClient::new(&url, ConnectionKind::Local, "secret-key".into(), None).unwrap();
        let err = client.list_sessions(false).await.unwrap_err();
        assert!(matches!(err, WahaClientError::ResponseTooLarge));
    }

    #[tokio::test]
    async fn list_sessions_parses_engine_object_from_live_http() {
        let body = r#"[{"name":"default","status":"WORKING","engine":{"engine":"GOWS"}}]"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let url = spawn_mock_http(resp.into_bytes()).await;
        let client =
            WahaClient::new(&url, ConnectionKind::Local, "secret-key".into(), None).unwrap();
        let sessions = client.list_sessions(true).await.unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].engine_name.as_deref(), Some("GOWS"));
    }

    #[tokio::test]
    async fn mark_chat_read_posts_to_waha_read_endpoint() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel::<String>();
        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut req_buf = [0u8; 4096];
                let n = socket.read(&mut req_buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&req_buf[..n]).to_string();
                let _ = tx.send(req.lines().next().unwrap_or_default().to_string());
                let body = "{}";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        let client = WahaClient::new(
            &format!("http://{addr}"),
            ConnectionKind::Local,
            "test-key".into(),
            None,
        )
        .unwrap();
        client
            .mark_chat_read("default", "628123@s.whatsapp.net")
            .await
            .unwrap();
        let request_line = rx.await.unwrap();
        assert!(
            request_line.starts_with("POST /api/default/chats/"),
            "request line: {request_line}"
        );
        assert!(
            request_line.contains("/messages/read"),
            "request line: {request_line}"
        );
    }

    #[test]
    fn waha_client_debug_redacts_api_key() {
        let client = WahaClient::new(
            "http://127.0.0.1:3000",
            ConnectionKind::Local,
            "super-secret-waha-key-123".into(),
            None,
        )
        .unwrap();
        let dbg = format!("{client:?}");
        assert!(!dbg.contains("super-secret-waha-key-123"));
        assert!(dbg.contains("[REDACTED]"));
    }

    async fn spawn_capture_mock() -> (String, tokio::sync::oneshot::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel::<String>();
        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = vec![0u8; 8192];
                let mut n = 0;
                // Baca sampai header+body utuh (Content-Length sederhana).
                loop {
                    match socket.read(&mut buf[n..]).await {
                        Ok(0) | Err(_) => break,
                        Ok(m) => {
                            n += m;
                            let text = String::from_utf8_lossy(&buf[..n]).to_string();
                            if let Some(pos) = text.find("\r\n\r\n") {
                                let want: usize = text[..pos]
                                    .lines()
                                    .find_map(|l| {
                                        l.to_ascii_lowercase()
                                            .strip_prefix("content-length:")
                                            .and_then(|v| v.trim().parse().ok())
                                    })
                                    .unwrap_or(0);
                                if text.len() - (pos + 4) >= want {
                                    break;
                                }
                            }
                            if n >= buf.len() {
                                break;
                            }
                        }
                    }
                }
                let _ = tx.send(String::from_utf8_lossy(&buf[..n]).to_string());
                let body = "{}";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        (format!("http://{addr}"), rx)
    }

    #[tokio::test]
    async fn remote_reaction_uses_put_api_reaction_embedded_uses_post_react() {
        let (url, rx) = spawn_capture_mock().await;
        let client = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        client
            .send_reaction("default", "628@c.us", "true_628@c.us_AAA", None, "x", true)
            .await
            .unwrap();
        let req = rx.await.unwrap();
        assert!(req.starts_with("PUT /api/reaction "), "req: {req}");
        assert!(
            req.contains("\"messageId\":\"true_628@c.us_AAA\""),
            "req: {req}"
        );
        assert!(req.contains("\"reaction\":\"x\""), "req: {req}");
        assert!(!req.contains("senderJid"), "req: {req}");

        let (url, rx) = spawn_capture_mock().await;
        let client = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        client
            .send_reaction("default", "628@c.us", "m1", Some("628@c.us"), "x", false)
            .await
            .unwrap();
        let req = rx.await.unwrap();
        assert!(req.starts_with("POST /api/react "), "req: {req}");
        assert!(req.contains("senderJid"), "req: {req}");
    }

    #[tokio::test]
    async fn presence_typing_archive_delete_endpoints() {
        let cases: Vec<(String, String)> = Vec::new();
        let _ = cases;
        // subscribe presence
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.subscribe_presence("default", "628@c.us").await.unwrap();
        assert!(rx
            .await
            .unwrap()
            .starts_with("POST /api/default/presence/628@c.us/subscribe "));
        // start typing
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.set_typing("default", "628@c.us", true).await.unwrap();
        let req = rx.await.unwrap();
        assert!(req.starts_with("POST /api/startTyping "), "req: {req}");
        assert!(req.contains("\"chatId\":\"628@c.us\""), "req: {req}");
        // archive resmi
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.set_chat_archived_remote("default", "628@c.us", true)
            .await
            .unwrap();
        assert!(rx
            .await
            .unwrap()
            .starts_with("POST /api/default/chats/628@c.us/archive "));
        // delete untuk semua
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.delete_message_for_everyone("default", "628@c.us", "true_628@c.us_AAA")
            .await
            .unwrap();
        assert!(rx
            .await
            .unwrap()
            .starts_with("DELETE /api/default/chats/628@c.us/messages/true_628@c.us_AAA "));
    }


    #[tokio::test]
    async fn message_ops_endpoints() {
        // edit PUT resmi
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.edit_message("default", "628@c.us", "M1", "baru").await.unwrap();
        let req = rx.await.unwrap();
        assert!(req.starts_with("PUT /api/default/chats/628@c.us/messages/M1 "), "req: {req}");
        assert!(req.contains("\"text\":\"baru\""), "req: {req}");
        // delete-for-me embedded saja; remote jujur error tanpa request
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.delete_message_for_me("default", "628@c.us", "M1", false).await.unwrap();
        assert!(rx.await.unwrap().starts_with("POST /api/default/chats/628@c.us/messages/M1/delete-for-me "));
        assert!(c.delete_message_for_me("default", "628@c.us", "M1", true).await.is_err());
        // forward remote format false_<chatId>_<id>
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.forward_message("default", "629@c.us", "628@c.us", "M1", false, true).await.unwrap();
        let req = rx.await.unwrap();
        assert!(req.starts_with("POST /api/forwardMessage "), "req: {req}");
        assert!(req.contains("false_628@c.us_M1"), "req: {req}");
        // pin + poll + location + contact
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.pin_message("default", "628@c.us", "M1", Some(604800)).await.unwrap();
        let req = rx.await.unwrap();
        assert!(req.starts_with("POST /api/default/chats/628@c.us/messages/M1/pin "), "req: {req}");
        assert!(req.contains("604800"), "req: {req}");
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.send_poll("default", "628@c.us", "Pilih?", &["A".into(), "B".into()], false, true).await.unwrap();
        let req = rx.await.unwrap();
        assert!(req.starts_with("POST /api/sendPoll "), "req: {req}");
        assert!(req.contains("multipleAnswers"), "req: {req}");
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.send_location("default", "628@c.us", -6.2, 106.8, "Jakarta", "", false).await.unwrap();
        assert!(rx.await.unwrap().starts_with("POST /api/default/sendLocation "));
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.send_contact_vcard("default", "628@c.us", "Budi", "6281234567890", true).await.unwrap();
        let req = rx.await.unwrap();
        assert!(req.starts_with("POST /api/sendContactVcard "), "req: {req}");
        assert!(req.contains("fullName"), "req: {req}");
    }

    #[tokio::test]
    async fn fetch_capabilities_failure_is_limited_not_embedded() {
        // Port tertutup -> probe gagal -> terbatas, bukan embedded optimistis.
        let client = WahaClient::new(
            "http://127.0.0.1:9",
            ConnectionKind::Local,
            "k".into(),
            None,
        )
        .unwrap();
        let caps = client.fetch_capabilities(false).await;
        assert_eq!(caps, EngineCapabilities::limited_unknown());
        assert!(!caps.appstate_sync && !caps.presence);
        let remote = client.fetch_capabilities(true).await;
        assert!(remote.remote_waha && remote.archive_remote && remote.presence);
    }
}


fn parse_sent_id(buf: &[u8]) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(buf).ok()?;
    v.get("id")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            v.get("key")
                .and_then(|k| k.get("id"))
                .and_then(|x| x.as_str())
                .map(str::to_string)
        })
}

fn parse_sticker_page(value: serde_json::Value) -> Result<StickerPageDto, WahaClientError> {
    if value.is_array() {
        let items: Vec<StickerDto> = serde_json::from_value(value)
            .map_err(|e| WahaClientError::Build(format!("Respons stiker tidak valid: {e}")))?;
        let total = items.len();
        return Ok(StickerPageDto {
            items,
            packs: Vec::new(),
            total,
            limit: total,
            offset: 0,
            has_more: false,
            counts: Default::default(),
        });
    }
    serde_json::from_value(value)
        .map_err(|e| WahaClientError::Build(format!("Respons stiker tidak valid: {e}")))
}

#[cfg(test)]
mod sticker_client_tests {
    use super::parse_sticker_page;

    #[test]
    fn parses_paginated_sticker_page_with_categories_and_packs() {
        let value = serde_json::json!({
            "items": [{
                "sha256": "a".repeat(64), "localPath": "stickers/a.webp",
                "mimetype": "image/webp", "isFavorite": true, "isRecent": true,
                "lastSentTs": 123, "source": "history-favorite",
                "packIds": ["pack-1"], "isAnimated": true, "state": "ready"
            }, {
                "sha256": "b".repeat(64), "mimetype": "image/webp",
                "state": "failed", "error": "download gagal"
            }],
            "packs": [{
                "packId": "pack-1", "name": "Paket Uji", "publisher": "Uji",
                "state": "partial", "stickerCount": 2, "readyCount": 1,
                "failedCount": 1, "stickerSha256s": ["a".repeat(64), "b".repeat(64)]
            }],
            "total": 130, "limit": 50, "offset": 0, "hasMore": true,
            "counts": {"total": 130, "recent": 65, "favorite": 26, "packs": 1,
                       "packItems": 2, "failed": 1, "pending": 0}
        });
        let page = parse_sticker_page(value).expect("page parses");
        assert_eq!(page.total, 130);
        assert!(page.has_more);
        assert!(page.items[0].is_favorite && page.items[0].is_recent);
        assert_eq!(page.items[0].pack_ids, vec!["pack-1".to_string()]);
        assert_eq!(page.items[1].state, "failed");
        assert_eq!(page.packs[0].sticker_count, 2);
        assert_eq!(page.counts.favorite, 26);
    }

    #[test]
    fn parses_legacy_bare_array_as_complete_page() {
        let value = serde_json::json!([{
            "sha256": "c".repeat(64), "localPath": "x.webp",
            "mimetype": "image/webp", "isFavorite": true
        }]);
        let page = parse_sticker_page(value).expect("legacy array parses");
        assert_eq!(page.total, 1);
        assert!(!page.has_more);
        assert_eq!(page.items[0].state, "ready");
        assert!(!page.items[0].is_recent);
    }
}
