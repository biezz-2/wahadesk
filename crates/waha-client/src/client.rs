use crate::dto::{
    parse_group_metadata, ChannelDto, ChatOverviewDto, ContactDto, MessageDto, QrResponseDto,
    ReplyQuote, SendMediaRequest, SendTextRequest, SendTextResponse, SendVoiceFile,
    SendVoiceRequest, SessionSummaryDto, StatusDto, StickerDto, StickerPageDto,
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
    /// Fitur tidak didukung backend ini (mis. daftar status/komunitas/
    /// library stiker di WAHA resmi). Pesan jujur per fitur untuk UI,
    /// bukan 404 mentah dan bukan sukses palsu.
    #[error("{0}")]
    Unsupported(String),
}

/// Backend di balik `WahaClient`: engine Go tertanam WahaDesk dengan
/// endpoint kustom, atau WAHA resmi (Remote HTTPS / Local eksternal)
/// dengan API publik waha.devlike.pro. Pemetaan endpoint berbeda per
/// backend; lihat docs/WAHA_REMOTE_MAPPING.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    Embedded,
    WahaOfficial,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendOutcome {
    Sent { message_id: Option<String> },
    AmbiguousTimeout,
    ReadOnly403,
}

/// Kode pairing 8 karakter berkelompok XXXX-XXXX.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingCode {
    pub code: String,
    /// Sisa jendela login bila engine melaporkannya; WAHA Remote
    /// resmi tidak melaporkannya (None = segera masukkan).
    pub expires_in_secs: Option<u64>,
}

/// Satu halaman hasil paginasi + total/has-more dari header engine
/// (X-Total-Count/X-Has-More). WAHA Remote tidak mengirim header
/// itu: total None, has_more diturunkan dari halaman penuh.
#[derive(Debug, Clone)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: Option<usize>,
    pub has_more: bool,
}

fn page_meta(headers: &HeaderMap, returned: usize, limit: usize) -> (Option<usize>, bool) {
    let total = headers
        .get("x-total-count")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    let has_more = headers
        .get("x-has-more")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.eq_ignore_ascii_case("true"))
        .unwrap_or(returned >= limit && limit > 0);
    (total, has_more)
}

/// Normalisasi nomor pairing ke digit internasional (kode negara,
/// tanpa awalan 0). Sama seperti validasi engine.
pub fn normalize_pairing_phone(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    let mut digits = String::new();
    for (i, c) in raw.chars().enumerate() {
        match c {
            '0'..='9' => digits.push(c),
            '+' if i == 0 => {}
            ' ' | '-' | '(' | ')' | '.' => {}
            _ => return Err("Nomor mengandung karakter tidak valid.".into()),
        }
    }
    if digits.starts_with('0') {
        return Err(
            "Nomor harus format internasional dengan kode negara, tanpa awalan 0 (contoh +62...)."
                .into(),
        );
    }
    if digits.len() < 7 || digits.len() > 15 {
        return Err("Panjang nomor internasional harus 7-15 digit termasuk kode negara.".into());
    }
    Ok(digits)
}

/// Kelompokkan kode pairing menjadi XXXX-XXXX.
pub fn format_pairing_code(code: &str) -> String {
    let clean: String = code
        .trim()
        .chars()
        .filter(|c| *c != '-')
        .collect::<String>()
        .to_ascii_uppercase();
    if clean.len() == 8 {
        format!("{}-{}", &clean[..4], &clean[4..])
    } else {
        clean
    }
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
        // WAHA resmi (Nest): {"message":"...","statusCode":422} atau
        // {"message":["..."],"error":"Bad Request"}. Engine tertanam:
        // {"error":"..."}. `message` string menang, kecuali "Bad Request"
        // generik yang kalah dari daftar message.
        if let Some(msg) = value.get("message").and_then(|v| v.as_str()) {
            if !msg.trim().is_empty() {
                return msg.chars().take(300).collect();
            }
        }
        if let Some(list) = value.get("message").and_then(|v| v.as_array()) {
            let joined = list
                .iter()
                .filter_map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join("; ");
            if !joined.trim().is_empty() {
                return joined.chars().take(300).collect();
            }
        }
        if let Some(msg) = value.get("error").and_then(|v| v.as_str()) {
            if !msg.trim().is_empty() {
                return msg.chars().take(300).collect();
            }
        }
    }
    body.chars().take(200).collect()
}

/// Percent-encode satu segmen path URL (RFC 3986): hanya karakter
/// unreserved (`A-Z a-z 0-9 - . _ ~`) yang dibiarkan mentah; sisanya
/// (termasuk `@`, spasi, `+`, `#`, `?`, `/`) menjadi `%XX` UTF-8.
/// Ini yang membuat chatId seperti `628...@s.whatsapp.net`,
/// `...@g.us`, `...@newsletter`, dan `...@lid` aman disisipkan ke
/// path endpoint WAHA remote maupun embedded.
///
/// Anti double-encode: escape yang sudah valid (`%` + dua digit hex,
/// mis. `%40`) dipertahankan apa adanya (digit hex dinormalkan ke
/// huruf besar), jadi id yang sudah ter-encode tidak berubah menjadi
/// `%2540`. Sebaliknya `%` yang bukan escape valid (`%zz`, `%4`,
/// `%` di akhir) di-encode menjadi `%25` agar tidak ditafsirkan
/// server sebagai escape.
///
/// Hanya untuk segmen path: body JSON dan query string TIDAK melewati
/// fungsi ini (chatId di body tetap mentah, query di-encode
/// `query_pairs_mut`).
fn encode_path_segment(segment: &str) -> String {
    // Segmen yang isinya hanya titik adalah segmen dot WHATWG
    // ("." / "..") yang dinormalkan parser URL; encode titiknya agar
    // bentuk ter-encode-nya eksplisit. `build_url` menolak segmen
    // semacam ini karena serialisasi URL tidak bisa mewakilinya
    // tanpa normalisasi.
    let encode_dots = segment == "." || segment == "..";
    let bytes = segment.as_bytes();
    let mut out = String::with_capacity(segment.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            out.push('%');
            out.push((bytes[i + 1] as char).to_ascii_uppercase());
            out.push((bytes[i + 2] as char).to_ascii_uppercase());
            i += 3;
            continue;
        }
        let unreserved = b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'_' | b'~')
            || (b == b'.' && !encode_dots);
        if unreserved {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
        i += 1;
    }
    out
}

fn unsupported(feature: &str) -> WahaClientError {
    WahaClientError::Unsupported(feature.to_string())
}

#[derive(Clone)]
pub struct WahaClient {
    base_url: Url,
    http: Client,
    api_key: SecretString,
    limiter: Arc<Semaphore>,
    backend: BackendKind,
}

impl std::fmt::Debug for WahaClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WahaClient")
            .field("base_url", &self.base_url.as_str())
            .field("backend", &self.backend)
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

        // Tebakan awal dari mode koneksi: Remote pasti WAHA resmi.
        // Local bisa engine tertanam ATAU WAHA resmi di 127.0.0.1;
        // pemanggil yang tahu instance-nya wajib menegaskan lewat
        // `with_backend_kind` (worker melakukannya).
        let backend = match mode {
            ConnectionKind::Remote => BackendKind::WahaOfficial,
            ConnectionKind::Local => BackendKind::Embedded,
        };
        Ok(Self {
            base_url: validated_url,
            http,
            api_key: SecretString::new(api_key),
            limiter: Arc::new(Semaphore::new(MAX_PARALLEL_REQUESTS)),
            backend,
        })
    }

    pub fn base_url(&self) -> &Url {
        &self.base_url
    }

    pub fn with_backend_kind(mut self, backend: BackendKind) -> Self {
        self.backend = backend;
        self
    }

    pub fn backend_kind(&self) -> BackendKind {
        self.backend
    }

    pub fn is_official_waha(&self) -> bool {
        self.backend == BackendKind::WahaOfficial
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
        // JANGAN pakai `path_segments_mut().push()`: encoder `url`
        // membiarkan `@` mentah (chatId lolos apa adanya ke path) dan
        // meng-encode `%` menjadi `%25` (double-encode id yang sudah
        // ter-encode). Encode tiap segmen sendiri lalu `set_path`,
        // yang mempertahankan escape `%XX` yang sudah ada. Prefix
        // path base URL (mis. reverse-proxy `/waha/`) dipertahankan.
        if segments.iter().any(|seg| *seg == "." || *seg == "..") {
            return Err(WahaClientError::Build(
                "Segmen path '.'/'..' tidak valid sebagai id endpoint".into(),
            ));
        }
        let base_path = url.path().trim_end_matches('/');
        let mut path = String::with_capacity(
            base_path.len() + segments.iter().map(|seg| seg.len() + 1).sum::<usize>(),
        );
        path.push_str(base_path);
        for seg in segments {
            path.push('/');
            path.push_str(&encode_path_segment(seg));
        }
        url.set_path(&path);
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

    /// Mulai sesi yang sudah ada (WAHA resmi & embedded sama):
    /// `POST /api/sessions/{session}/start`.
    pub async fn start_session(&self, session: &str) -> Result<(), WahaClientError> {
        let session = validate_session_name(session)?;
        self.send_json(
            reqwest::Method::POST,
            &["api", "sessions", session, "start"],
            Some(serde_json::json!({})),
        )
        .await?;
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

    /// Minta kode pairing 8 karakter: POST /api/{session}/auth/request-code
    /// (endpoint resmi WAHA; engine embedded memakai bentuk sama via
    /// whatsmeow PairPhone). Server tanpa endpoint ini -> galat jujur
    /// menyuruh memakai QR, bukan kode palsu.
    pub async fn request_pairing_code(
        &self,
        session: &str,
        phone: &str,
    ) -> Result<PairingCode, WahaClientError> {
        let session = validate_session_name(session)?;
        let phone = normalize_pairing_phone(phone).map_err(WahaClientError::Build)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(&["api", session, "auth", "request-code"], &[])?;
        let resp = self
            .http
            .post(url)
            .headers(self.auth_headers()?)
            .json(&serde_json::json!({ "phoneNumber": phone }))
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let (buf, _headers) = match self.read_bounded_bytes(resp, MAX_JSON_BODY_BYTES).await {
            Ok(v) => v,
            Err(WahaClientError::HttpStatus { status, message })
                if matches!(status, 404 | 405 | 422 | 501) =>
            {
                return Err(WahaClientError::HttpStatus {
                    status,
                    message: format!(
                        "endpoint kode pairing (auth/request-code) tidak tersedia di server ini ({message}); gunakan kode QR"
                    ),
                });
            }
            Err(e) => return Err(e),
        };
        #[derive(serde::Deserialize)]
        struct PairingDto {
            code: Option<String>,
            #[serde(rename = "expiresInSeconds")]
            expires_in_seconds: Option<u64>,
        }
        let dto: PairingDto = serde_json::from_slice(&buf).map_err(|_| {
            WahaClientError::Decode(
                "server tidak mengembalikan kode pairing yang dapat dibaca; gunakan kode QR"
                    .into(),
            )
        })?;
        let code = dto
            .code
            .map(|c| format_pairing_code(&c))
            .filter(|c| c.replace('-', "").len() == 8)
            .ok_or_else(|| {
                WahaClientError::Decode(
                    "server tidak mengembalikan kode pairing 8 karakter; gunakan kode QR".into(),
                )
            })?;
        Ok(PairingCode {
            code,
            expires_in_secs: dto.expires_in_seconds.filter(|s| *s > 0),
        })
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
        Ok(self
            .list_chats_page_total(account_id, session, limit, offset, filter)
            .await?
            .items)
    }

    /// Seperti list_chats_page + total/has-more dari header engine.
    pub async fn list_chats_page_total(
        &self,
        account_id: &str,
        session: &str,
        limit: usize,
        offset: usize,
        filter: Option<&str>,
    ) -> Result<Page<Chat>, WahaClientError> {
        let session = validate_session_name(session)?;
        let capped = limit.clamp(1, 200);
        if self.is_official_waha() {
            // WAHA resmi overview tidak mengenal parameter filter kustom
            // engine tertanam. Saluran punya endpoint sendiri; arsip
            // disaring dari field `_chat.archived` hasil overview.
            match filter {
                Some("channel") => {
                    let channels = self.list_channels(account_id, session).await?;
                    let total = channels.len();
                    let items: Vec<Chat> =
                        channels.into_iter().skip(offset).take(capped).collect();
                    let has_more = offset + items.len() < total;
                    return Ok(Page {
                        items,
                        total: Some(total),
                        has_more,
                    });
                }
                Some("archived") => {
                    let mut archived = Vec::new();
                    let mut scan_offset = 0usize;
                    // Batas pindai 25x200 sama dengan paginasi worker.
                    for _ in 0..25 {
                        let page = self
                            .overview_page(account_id, session, 200, scan_offset, None)
                            .await?;
                        let n = page.items.len();
                        archived.extend(page.items.into_iter().filter(|c| c.is_archived));
                        scan_offset += n;
                        if n < 200 || archived.len() >= offset + capped {
                            break;
                        }
                    }
                    let total = archived.len();
                    let items: Vec<Chat> =
                        archived.into_iter().skip(offset).take(capped).collect();
                    let has_more = offset + items.len() < total;
                    return Ok(Page {
                        items,
                        total: Some(total),
                        has_more,
                    });
                }
                _ => {
                    return self
                        .overview_page(account_id, session, capped, offset, None)
                        .await;
                }
            }
        }
        self.overview_page(account_id, session, capped, offset, filter)
            .await
    }

    async fn overview_page(
        &self,
        account_id: &str,
        session: &str,
        limit: usize,
        offset: usize,
        filter: Option<&str>,
    ) -> Result<Page<Chat>, WahaClientError> {
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let mut query = vec![("limit", limit.to_string()), ("offset", offset.to_string())];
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
        let (buf, headers) = self.read_bounded_bytes(resp, MAX_JSON_BODY_BYTES).await?;
        let dtos: Vec<ChatOverviewDto> =
            serde_json::from_slice(&buf).map_err(|e| WahaClientError::Decode(e.to_string()))?;
        let items: Vec<Chat> = dtos
            .into_iter()
            .map(|d| d.into_domain(account_id))
            .collect();
        let (total, has_more) = page_meta(&headers, items.len(), limit);
        Ok(Page {
            items,
            total,
            has_more,
        })
    }

    /// Saluran yang diikuti/dimiliki. WAHA resmi:
    /// `GET /api/{session}/channels`. Embedded: overview filter channel
    /// (engine tertanam tidak punya endpoint channels tersendiri).
    pub async fn list_channels(
        &self,
        account_id: &str,
        session: &str,
    ) -> Result<Vec<Chat>, WahaClientError> {
        let session = validate_session_name(session)?;
        if !self.is_official_waha() {
            return Ok(self
                .overview_page(account_id, session, 200, 0, Some("channel"))
                .await?
                .items);
        }
        let value = self
            .get_json_value(&["api", session, "channels"], &[])
            .await?;
        let dtos: Vec<ChannelDto> = serde_json::from_value(value)
            .map_err(|e| WahaClientError::Decode(format!("daftar saluran tidak valid: {e}")))?;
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
        Ok(self
            .list_messages_page(account_id, session, chat_id, limit, since_ts, None, 0)
            .await?
            .items)
    }

    /// Satu halaman pesan. `before` = cursor (timestamp, message_id)
    /// pesan tertua yang sudah dimuat (engine embedded, keyset);
    /// `offset` untuk WAHA Remote resmi yang tidak mengenal cursor
    /// kita. Keduanya tidak dipakai bersamaan oleh worker.
    pub async fn list_messages_page(
        &self,
        account_id: &str,
        session: &str,
        chat_id: &str,
        limit: usize,
        since_ts: Option<i64>,
        before: Option<(i64, &str)>,
        offset: usize,
    ) -> Result<Page<Message>, WahaClientError> {
        let session = validate_session_name(session)?;
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let capped = limit.clamp(1, 50);
        let mut query = vec![("limit", capped.to_string())];
        if self.is_official_waha() {
            // Agar media.url terisi untuk unduhan; tanpa ini WAHA bisa
            // mengembalikan hasMedia=true dengan media.url null.
            query.push(("downloadMedia", "true".to_string()));
        }
        if let Some(ts) = since_ts {
            query.push(("filter.timestamp.gte", ts.to_string()));
        }
        if let Some((before_ts, before_id)) = before {
            query.push(("before_ts", before_ts.to_string()));
            query.push(("before_id", before_id.to_string()));
        }
        if offset > 0 {
            query.push(("offset", offset.to_string()));
        }
        let url = self.build_url(&["api", session, "chats", chat_id, "messages"], &query)?;
        let resp = self
            .http
            .get(url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let (buf, headers) = self.read_bounded_bytes(resp, MAX_JSON_BODY_BYTES).await?;
        let dtos: Vec<MessageDto> =
            serde_json::from_slice(&buf).map_err(|e| WahaClientError::Decode(e.to_string()))?;
        let items: Vec<Message> = dtos
            .into_iter()
            .map(|d| d.into_domain(account_id, chat_id))
            .collect();
        let (total, has_more) = page_meta(&headers, items.len(), capped);
        Ok(Page {
            items,
            total,
            has_more,
        })
    }

    pub async fn download_avatar(
        &self,
        session: &str,
        chat_id: &str,
    ) -> Result<Vec<u8>, WahaClientError> {
        let session = validate_session_name(session)?;
        if self.is_official_waha() {
            // Resmi: GET /api/{session}/chats/{chatId}/picture -> {url}
            let value = self
                .get_json_value(&["api", session, "chats", chat_id, "picture"], &[])
                .await?;
            let url = value
                .get("url")
                .and_then(|v| v.as_str())
                .filter(|u| !u.trim().is_empty())
                .ok_or_else(|| WahaClientError::HttpStatus {
                    status: 404,
                    message: "Foto profil tidak tersedia untuk chat ini.".into(),
                })?;
            let (bytes, _) = self.download_url_bytes(url, 2 * 1024 * 1024, 30).await?;
            return Ok(bytes);
        }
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
        if self.is_official_waha() {
            return self
                .download_media_official(session, message_id, thumb_only)
                .await;
        }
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

    /// Unduh media WAHA resmi: tidak ada endpoint per-messageId seperti
    /// engine tertanam. Ambil pesan via
    /// `GET /api/{session}/chats/all/messages/{messageId}?downloadMedia=true`
    /// lalu unduh `media.url` (`/api/files/...`) dengan X-Api-Key.
    /// Thumbnail per pesan tidak disediakan WAHA resmi.
    async fn download_media_official(
        &self,
        session: &str,
        message_id: &str,
        thumb_only: bool,
    ) -> Result<DownloadedMedia, WahaClientError> {
        if thumb_only {
            return Err(unsupported(
                "Thumbnail media tidak tersedia di WAHA Remote; unduh media penuh untuk melihatnya.",
            ));
        }
        let value = self
            .get_json_value(
                &["api", session, "chats", "all", "messages", message_id],
                &[("downloadMedia", "true".to_string())],
            )
            .await?;
        let media = value.get("media").cloned().unwrap_or_default();
        let url = media
            .get("url")
            .and_then(|v| v.as_str())
            .filter(|u| !u.trim().is_empty())
            .ok_or_else(|| {
                unsupported(
                    "WAHA Remote tidak mengembalikan URL media untuk pesan ini (media mungkin belum terunduh di server atau sudah kedaluwarsa).",
                )
            })?
            .to_string();
        let filename = media
            .get("filename")
            .and_then(|v| v.as_str())
            .filter(|f| !f.trim().is_empty())
            .map(|f| f.to_string());
        let declared_mime = media
            .get("mimetype")
            .and_then(|v| v.as_str())
            .map(|m| m.to_string());
        let (bytes, headers) = self
            .download_url_bytes(&url, MAX_MEDIA_BODY_BYTES, 90)
            .await?;
        let content_type = headers
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
            .or(declared_mime)
            .unwrap_or_else(|| "application/octet-stream".to_string());
        Ok(DownloadedMedia {
            bytes,
            content_type,
            // Path lokal server WAHA tidak pernah dipercaya/dipakai.
            local_path: None,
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
        if self.is_official_waha() {
            return Err(unsupported(
                "Daftar status tidak tersedia di WAHA Remote (tidak ada API daftar status resmi); status baru hanya muncul saat diterima. Posting status tetap bisa.",
            ));
        }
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
        if self.is_official_waha() {
            return Err(unsupported(
                "Perpustakaan stiker tersinkron tidak tersedia di WAHA Remote (tidak ada API stiker resmi); mengirim stiker dari berkas tetap bisa.",
            ));
        }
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
        if self.is_official_waha() {
            return Err(unsupported(
                "Sinkronisasi stiker tidak tersedia di WAHA Remote (tidak ada API stiker resmi).",
            ));
        }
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
        if self.is_official_waha() {
            return Err(unsupported(
                "Unduh stiker dari perpustakaan tidak tersedia di WAHA Remote (tidak ada API stiker resmi).",
            ));
        }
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
        if self.is_official_waha() {
            // Resmi: reply hanya `reply_to` = id pesan penuh; field
            // kutipan terstruktur kustom engine tertanam tidak dikirim.
            let mut body = serde_json::json!({
                "session": session,
                "chatId": chat_id,
                "text": text,
            });
            if let Some(reply) = reply {
                body["reply_to"] = serde_json::Value::String(reply.message_id.to_string());
            }
            let resp = match self
                .http
                .post(url)
                .headers(self.auth_headers()?)
                .json(&body)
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
            return Ok(SendOutcome::Sent {
                message_id: parsed.id,
            });
        }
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
        self.send_media_with_voice_meta(
            session, chat_id, kind, filename, mimetype, raw_bytes, caption, None, false,
        )
        .await
    }

    /// Kirim media; untuk `kind="voice"` sertakan durasi+waveform.
    /// Engine tertanam: `POST /api/sendMedia` kind=voice ->
    /// AudioMessage PTT=true + seconds + waveform. WAHA Remote resmi
    /// tidak punya sendMedia: voice lewat `POST /api/sendVoice`
    /// (PTT melekat endpoint, convert=false karena sudah OGG/Opus;
    /// durasi/waveform tidak diterima API WAHA, dihitung server).
    #[allow(clippy::too_many_arguments)]
    pub async fn send_media_with_voice_meta(
        &self,
        session: &str,
        chat_id: &str,
        kind: &str,
        filename: &str,
        mimetype: &str,
        raw_bytes: &[u8],
        caption: &str,
        voice_meta: Option<(i64, &[u8])>,
        remote_waha: bool,
    ) -> Result<(Option<String>, Option<String>), WahaClientError> {
        let session = validate_session_name(session)?;
        if raw_bytes.len() > MAX_MEDIA_BODY_BYTES {
            return Err(WahaClientError::ResponseTooLarge);
        }
        let data_base64 = base64::engine::general_purpose::STANDARD.encode(raw_bytes);
        if self.is_official_waha() {
            // Pemetaan kind -> endpoint resmi. WAHA tidak punya
            // sendMedia generik; payload file:{mimetype,filename,data}.
            let endpoint = match kind {
                "image" => "sendImage",
                "video" => "sendVideo",
                "gif" if mimetype.starts_with("video/") => "sendVideo",
                "gif" => "sendImage",
                "sticker" => "sendSticker",
                "voice" => "sendVoice",
                "audio" if mimetype.contains("opus") => "sendVoice",
                _ => "sendFile",
            };
            let mut body = serde_json::json!({
                "session": session,
                "chatId": chat_id,
                "file": {
                    "mimetype": mimetype,
                    "filename": filename,
                    "data": data_base64,
                },
            });
            if !caption.trim().is_empty() && !matches!(endpoint, "sendSticker" | "sendVoice") {
                body["caption"] = serde_json::Value::String(caption.to_string());
            }
            if endpoint == "sendVoice" && !mimetype.contains("opus") {
                // Voice note WhatsApp wajib ogg/opus; minta WAHA konversi.
                body["convert"] = serde_json::Value::Bool(true);
            }
            let buf = self
                .send_json(reqwest::Method::POST, &["api", endpoint], Some(body))
                .await?;
            let value: serde_json::Value = if buf.is_empty() {
                serde_json::Value::Null
            } else {
                serde_json::from_slice(&buf).map_err(|e| WahaClientError::Decode(e.to_string()))?
            };
            let id = value
                .get("id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let media_ref = value
                .get("media")
                .and_then(|m| m.get("url"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            return Ok((id, media_ref));
        }
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        if remote_waha && kind == "voice" {
            let url = self.build_url(&["api", "sendVoice"], &[])?;
            let payload = SendVoiceRequest {
                session,
                chat_id,
                file: SendVoiceFile {
                    mimetype,
                    filename,
                    data: base64::engine::general_purpose::STANDARD.encode(raw_bytes),
                },
                convert: false,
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
            return Ok((parsed.id, parsed.media_ref));
        }
        let url = self.build_url(&["api", "sendMedia"], &[])?;
        let payload = SendMediaRequest {
            session,
            chat_id,
            kind,
            filename,
            mimetype,
            data_base64,
            caption,
            duration_s: voice_meta.map(|(d, _)| d),
            waveform: voice_meta
                .map(|(_, w)| base64::engine::general_purpose::STANDARD.encode(w)),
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
        self.send_json_query(method, segments, &[], body).await
    }

    async fn send_json_query(
        &self,
        method: reqwest::Method,
        segments: &[&str],
        query: &[(&str, String)],
        body: Option<serde_json::Value>,
    ) -> Result<Vec<u8>, WahaClientError> {
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let url = self.build_url(segments, query)?;
        let mut req = self.http.request(method, url).headers(self.auth_headers()?);
        if let Some(body) = body {
            req = req.json(&body);
        }
        let resp = req.send().await.map_err(map_reqwest_error)?;
        let (buf, _) = self.read_bounded_bytes(resp, MAX_JSON_BODY_BYTES).await?;
        Ok(buf)
    }

    async fn get_json_value(
        &self,
        segments: &[&str],
        query: &[(&str, String)],
    ) -> Result<serde_json::Value, WahaClientError> {
        let buf = self
            .send_json_query(reqwest::Method::GET, segments, query, None)
            .await?;
        if buf.is_empty() {
            return Ok(serde_json::Value::Null);
        }
        serde_json::from_slice(&buf).map_err(|e| WahaClientError::Decode(e.to_string()))
    }

    /// Unduh berkas dari URL yang dikembalikan WAHA resmi (media.url /
    /// picture.url). API key hanya dikirim bila origin sama dengan base
    /// URL WAHA; ke CDN WhatsApp tidak ada kredensial yang bocor.
    /// Redirect tidak diikuti (kebijakan client), skema wajib http/https.
    async fn download_url_bytes(
        &self,
        raw_url: &str,
        max_bytes: usize,
        timeout_secs: u64,
    ) -> Result<(Vec<u8>, HeaderMap), WahaClientError> {
        let url = Url::parse(raw_url.trim())
            .map_err(|e| WahaClientError::Build(format!("URL unduhan tidak valid: {e}")))?;
        if url.scheme() != "http" && url.scheme() != "https" {
            return Err(WahaClientError::Build(
                "URL unduhan bukan http/https; ditolak.".into(),
            ));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(WahaClientError::Build(
                "URL unduhan berisi kredensial; ditolak.".into(),
            ));
        }
        let same_origin = url.scheme() == self.base_url.scheme()
            && url.host_str() == self.base_url.host_str()
            && url.port_or_known_default() == self.base_url.port_or_known_default();
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let mut req = self
            .http
            .get(url)
            .timeout(Duration::from_secs(timeout_secs));
        if same_origin {
            req = req.headers(self.auth_headers()?);
        }
        let resp = req.send().await.map_err(map_reqwest_error)?;
        self.read_bounded_bytes(resp, max_bytes).await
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
        if remote_waha || self.is_official_waha() {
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

    /// Capability nyata per backend.
    ///
    /// WAHA resmi tidak punya endpoint capabilities: probe
    /// `GET /api/sessions?all=true`, baca nama engine, lalu turunkan
    /// capability dari tabel fitur docs per engine. Probe gagal
    /// (server mati/API key salah/bukan WAHA) -> `limited_remote_unknown`,
    /// bukan klaim optimistis. `is_remote` dipertahankan untuk
    /// kompatibilitas pemanggil lama; BackendKind client menang.
    ///
    /// Embedded: probe `/api/capabilities` kustom; gagal ->
    /// `limited_unknown`. Field baru yang belum dilaporkan engine lama
    /// (status_list/channels/star_sync) diisi dari fakta embedded.
    pub async fn fetch_capabilities(&self, is_remote: bool) -> EngineCapabilities {
        if self.is_official_waha() || is_remote {
            return match self.list_sessions(true).await {
                Ok(sessions) => {
                    let engine = sessions.iter().find_map(|s| s.engine_name.as_deref());
                    let mut caps = EngineCapabilities::remote_waha_for_engine(engine);
                    // Versi server hanya bila endpoint-nya ada dan
                    // menjawab; kegagalan diabaikan (None = tak diketahui).
                    if let Ok(value) = self
                        .get_json_value(&["api", "server", "version"], &[])
                        .await
                    {
                        caps.server_version = value
                            .get("version")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                    }
                    caps
                }
                Err(_) => EngineCapabilities::limited_remote_unknown(),
            };
        }
        let Ok(url) = self.build_url(&["api", "capabilities"], &[]) else {
            return EngineCapabilities::limited_unknown();
        };
        let Ok(headers) = self.auth_headers() else {
            return EngineCapabilities::limited_unknown();
        };
        let Ok(_permit) = self.limiter.acquire().await else {
            return EngineCapabilities::limited_unknown();
        };
        match self.http.get(url).headers(headers).send().await {
            Ok(resp) => match self.read_bounded_json::<EngineCapabilities>(resp).await {
                Ok(mut caps) => {
                    if !caps.remote_waha {
                        // Engine lama belum melaporkan field ini padahal
                        // endpoint-nya ada (statuses/overview channel/star).
                        caps.status_list = true;
                        caps.channels = true;
                        caps.star_sync = true;
                        if caps.engine_name.is_none() {
                            caps.engine_name = Some("EMBEDDED-WHATSMEOW".into());
                        }
                    }
                    caps
                }
                Err(_) => EngineCapabilities::limited_unknown(),
            },
            Err(_) => EngineCapabilities::limited_unknown(),
        }
    }

    pub async fn get_group_info(
        &self,
        session: &str,
        group_jid: &str,
    ) -> Result<GroupMetadata, WahaClientError> {
        let session = validate_session_name(session)?;
        // Resmi: GET /api/{session}/groups/{groupId}
        // Embedded kustom: GET /api/{session}/groups/{jid}/info
        let value = if self.is_official_waha() {
            self.get_json_value(&["api", session, "groups", group_jid], &[])
                .await?
        } else {
            self.get_json_value(&["api", session, "groups", group_jid, "info"], &[])
                .await?
        };
        Ok(parse_group_metadata(&value, group_jid))
    }

    pub async fn list_communities(
        &self,
        session: &str,
    ) -> Result<Vec<CommunitySummary>, WahaClientError> {
        if self.is_official_waha() {
            return Err(unsupported(
                "Komunitas tidak tersedia di WAHA Remote (tidak ada API komunitas resmi); grup komunitas tetap muncul sebagai grup biasa di daftar chat.",
            ));
        }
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
        if self.is_official_waha() {
            // Resmi: POST /api/{session}/status/text|image|video|voice
            let (endpoint, body) = match payload {
                StatusPostPayload::Text {
                    text,
                    background_hex,
                } => {
                    let color = if background_hex.starts_with('#') {
                        background_hex.clone()
                    } else {
                        format!("#{background_hex}")
                    };
                    (
                        "text",
                        serde_json::json!({
                            "text": text,
                            "backgroundColor": color,
                            "font": 1,
                        }),
                    )
                }
                StatusPostPayload::Media {
                    media_kind,
                    filename,
                    mimetype,
                    data_base64,
                    caption,
                } => {
                    let endpoint = match media_kind.as_str() {
                        "image" => "image",
                        "video" => "video",
                        "voice" | "audio" => "voice",
                        other => {
                            return Err(unsupported(&format!(
                                "Status media jenis {other} tidak didukung WAHA Remote."
                            )))
                        }
                    };
                    let mut body = serde_json::json!({
                        "file": {
                            "mimetype": mimetype,
                            "filename": filename,
                            "data": data_base64,
                        },
                    });
                    if !caption.trim().is_empty() && endpoint != "voice" {
                        body["caption"] = serde_json::Value::String(caption.clone());
                    }
                    (endpoint, body)
                }
            };
            let buf = self
                .send_json(
                    reqwest::Method::POST,
                    &["api", session, "status", endpoint],
                    Some(body),
                )
                .await?;
            let parsed: SendTextResponse = if buf.is_empty() {
                SendTextResponse {
                    id: None,
                    media_ref: None,
                }
            } else {
                serde_json::from_slice(&buf).map_err(|e| WahaClientError::Decode(e.to_string()))?
            };
            return Ok(parsed.id.unwrap_or_default());
        }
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

    // --- Grup/komunitas/saluran/admin/blokir (engine groups_admin.go;
    // blokir & saluran setara endpoint WAHA resmi) ---

    pub async fn set_contact_blocked(
        &self,
        session: &str,
        contact_jid: &str,
        blocked: bool,
    ) -> Result<Vec<wahadesk_core::BlockedContact>, WahaClientError> {
        let session = validate_session_name(session)?;
        let action = if blocked { "block" } else { "unblock" };
        let buf = self
            .send_json(
                reqwest::Method::POST,
                &["api", session, "contacts", contact_jid, action],
                Some(serde_json::json!({})),
            )
            .await?;
        let body: serde_json::Value =
            serde_json::from_slice(&buf).map_err(|e| WahaClientError::Decode(e.to_string()))?;
        let list = body
            .get("blocked_contacts")
            .cloned()
            .unwrap_or(serde_json::Value::Array(vec![]));
        serde_json::from_value(list).map_err(|e| WahaClientError::Decode(e.to_string()))
    }

    pub async fn list_blocked_contacts(
        &self,
        session: &str,
    ) -> Result<Vec<wahadesk_core::BlockedContact>, WahaClientError> {
        let session = validate_session_name(session)?;
        let buf = self
            .send_json(
                reqwest::Method::GET,
                &["api", session, "contacts", "blocked"],
                None,
            )
            .await?;
        serde_json::from_slice(&buf).map_err(|e| WahaClientError::Decode(e.to_string()))
    }

    pub async fn create_group(
        &self,
        session: &str,
        name: &str,
        participants: &[String],
        description: &str,
        community_jid: Option<&str>,
    ) -> Result<GroupMetadata, WahaClientError> {
        let session = validate_session_name(session)?;
        let buf = self
            .send_json(
                reqwest::Method::POST,
                &["api", session, "groups"],
                Some(serde_json::json!({
                    "name": name,
                    "participants": participants,
                    "description": description,
                    "community_jid": community_jid,
                })),
            )
            .await?;
        serde_json::from_slice(&buf).map_err(|e| WahaClientError::Decode(e.to_string()))
    }

    pub async fn create_community(
        &self,
        session: &str,
        name: &str,
        description: &str,
    ) -> Result<GroupMetadata, WahaClientError> {
        let session = validate_session_name(session)?;
        let buf = self
            .send_json(
                reqwest::Method::POST,
                &["api", session, "communities"],
                Some(serde_json::json!({ "name": name, "description": description })),
            )
            .await?;
        serde_json::from_slice(&buf).map_err(|e| WahaClientError::Decode(e.to_string()))
    }

    pub async fn create_channel(
        &self,
        session: &str,
        name: &str,
        description: &str,
    ) -> Result<wahadesk_core::CreatedChannel, WahaClientError> {
        let session = validate_session_name(session)?;
        let buf = self
            .send_json(
                reqwest::Method::POST,
                &["api", session, "channels"],
                Some(serde_json::json!({ "name": name, "description": description })),
            )
            .await?;
        serde_json::from_slice(&buf).map_err(|e| WahaClientError::Decode(e.to_string()))
    }

    pub async fn group_invite_info(
        &self,
        session: &str,
        code: &str,
    ) -> Result<GroupMetadata, WahaClientError> {
        let session = validate_session_name(session)?;
        let buf = self
            .send_json(
                reqwest::Method::POST,
                &["api", session, "groups", "invite-info"],
                Some(serde_json::json!({ "code": code })),
            )
            .await?;
        serde_json::from_slice(&buf).map_err(|e| WahaClientError::Decode(e.to_string()))
    }

    pub async fn join_group_with_link(
        &self,
        session: &str,
        code: &str,
    ) -> Result<GroupMetadata, WahaClientError> {
        let session = validate_session_name(session)?;
        let buf = self
            .send_json(
                reqwest::Method::POST,
                &["api", session, "groups", "join"],
                Some(serde_json::json!({ "code": code })),
            )
            .await?;
        serde_json::from_slice(&buf).map_err(|e| WahaClientError::Decode(e.to_string()))
    }

    pub async fn update_group_participants(
        &self,
        session: &str,
        group_jid: &str,
        action: &str,
        participants: &[String],
    ) -> Result<(), WahaClientError> {
        let session = validate_session_name(session)?;
        self.send_json(
            reqwest::Method::POST,
            &["api", session, "groups", group_jid, "participants"],
            Some(serde_json::json!({ "action": action, "participants": participants })),
        )
        .await?;
        Ok(())
    }

    pub async fn update_group_settings(
        &self,
        session: &str,
        group_jid: &str,
        settings: &wahadesk_core::GroupSettingsUpdate,
    ) -> Result<GroupMetadata, WahaClientError> {
        let session = validate_session_name(session)?;
        let payload = serde_json::to_value(settings)
            .map_err(|e| WahaClientError::Decode(e.to_string()))?;
        let buf = self
            .send_json(
                reqwest::Method::POST,
                &["api", session, "groups", group_jid, "settings"],
                Some(payload),
            )
            .await?;
        serde_json::from_slice(&buf).map_err(|e| WahaClientError::Decode(e.to_string()))
    }

    pub async fn group_invite_link(
        &self,
        session: &str,
        group_jid: &str,
        reset: bool,
    ) -> Result<String, WahaClientError> {
        let session = validate_session_name(session)?;
        // Pola path existing; reset lewat query tidak dipakai send_json,
        // jadi reset dikirim sebagai segmen tidak — gunakan GET biasa
        // dan reset hanya bila engine mendukung ?reset=1 (build_url).
        let _permit = self
            .limiter
            .acquire()
            .await
            .map_err(|_| WahaClientError::Build("Semaphore tertutup".into()))?;
        let query: Vec<(&str, String)> = if reset { vec![("reset", "1".to_string())] } else { vec![] };
        let url = self.build_url(
            &["api", session, "groups", group_jid, "invite-link"],
            &query,
        )?;
        let resp = self
            .http
            .get(url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(map_reqwest_error)?;
        let body: serde_json::Value = self.read_bounded_json(resp).await?;
        Ok(body
            .get("invite_link")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string())
    }

    pub async fn sync_chat_state(
        &self,
        session: &str,
        chat_jid: &str,
        mutation: &ChatAppStateMutation,
    ) -> Result<bool, WahaClientError> {
        let session = validate_session_name(session)?;
        if self.is_official_waha() {
            // Pemetaan appstate kustom -> endpoint resmi yang ada.
            // Pin/mute/favorite/lock chat tidak ada di WAHA resmi:
            // Ok(false) = hanya lokal, banner pemanggil harus jujur.
            return match mutation {
                ChatAppStateMutation::Archive { archived } => self
                    .set_chat_archived_remote(session, chat_jid, *archived)
                    .await
                    .map(|()| true),
                ChatAppStateMutation::StarMessage {
                    message_id,
                    starred,
                } => self
                    .send_json(
                        reqwest::Method::PUT,
                        &["api", "star"],
                        Some(serde_json::json!({
                            "session": session,
                            "chatId": chat_jid,
                            "messageId": message_id,
                            "star": starred,
                        })),
                    )
                    .await
                    .map(|_| true),
                ChatAppStateMutation::MarkRead { read: true } => {
                    self.mark_chat_read(session, chat_jid).await.map(|()| true)
                }
                ChatAppStateMutation::MarkRead { read: false } => self
                    .send_json(
                        reqwest::Method::POST,
                        &["api", session, "chats", chat_jid, "unread"],
                        Some(serde_json::json!({})),
                    )
                    .await
                    .map(|_| true),
                ChatAppStateMutation::Mute { .. }
                | ChatAppStateMutation::Pin { .. }
                | ChatAppStateMutation::Favorite { .. }
                | ChatAppStateMutation::Lock { .. } => Ok(false),
            };
        }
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

    /// Daftar kontak WAHA resmi: `GET /api/contacts/all?session=`.
    /// Engine tertanam tidak punya API kontak -> Unsupported.
    pub async fn list_contacts(&self, session: &str) -> Result<Vec<ContactDto>, WahaClientError> {
        if !self.is_official_waha() {
            return Err(unsupported("API kontak tidak tersedia di engine tertanam."));
        }
        let session = validate_session_name(session)?;
        let value = self
            .get_json_value(
                &["api", "contacts", "all"],
                &[("session", session.to_string())],
            )
            .await?;
        serde_json::from_value(value)
            .map_err(|e| WahaClientError::Decode(format!("daftar kontak tidak valid: {e}")))
    }

    /// Satu kontak WAHA resmi: `GET /api/contacts?contactId=&session=`.
    pub async fn get_contact(
        &self,
        session: &str,
        contact_id: &str,
    ) -> Result<ContactDto, WahaClientError> {
        if !self.is_official_waha() {
            return Err(unsupported("API kontak tidak tersedia di engine tertanam."));
        }
        let session = validate_session_name(session)?;
        let value = self
            .get_json_value(
                &["api", "contacts"],
                &[
                    ("contactId", contact_id.to_string()),
                    ("session", session.to_string()),
                ],
            )
            .await?;
        let single = match value {
            serde_json::Value::Array(mut arr) if !arr.is_empty() => arr.remove(0),
            other => other,
        };
        serde_json::from_value(single)
            .map_err(|e| WahaClientError::Decode(format!("kontak tidak valid: {e}")))
    }

    /// URL foto profil kontak WAHA resmi:
    /// `GET /api/contacts/profile-picture?contactId=&session=`.
    pub async fn contact_profile_picture(
        &self,
        session: &str,
        contact_id: &str,
    ) -> Result<Option<String>, WahaClientError> {
        if !self.is_official_waha() {
            return Err(unsupported("API kontak tidak tersedia di engine tertanam."));
        }
        let session = validate_session_name(session)?;
        let value = self
            .get_json_value(
                &["api", "contacts", "profile-picture"],
                &[
                    ("contactId", contact_id.to_string()),
                    ("session", session.to_string()),
                ],
            )
            .await?;
        Ok(value
            .get("profilePictureURL")
            .and_then(|v| v.as_str())
            .filter(|u| !u.trim().is_empty())
            .map(|u| u.to_string()))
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
    async fn group_admin_endpoints_parse_mock_http() {
        // Buat grup -> GroupMetadata dengan my_role/settings.
        let body = r#"{"chat_id":"120363000000000001@g.us","name":"Grup Uji","description":"","participant_count":2,"members":[],"is_announcement":false,"can_add_group":true,"my_role":"admin","announce_only":true,"locked":false}"#;
        let resp = format!(
            "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let url = spawn_mock_http(resp.into_bytes()).await;
        let client =
            WahaClient::new(&url, ConnectionKind::Local, "secret-key".into(), None).unwrap();
        let meta = client
            .create_group(
                "default",
                "Grup Uji",
                &["6281200000001@s.whatsapp.net".to_string()],
                "",
                None,
            )
            .await
            .unwrap();
        assert_eq!(meta.my_role, "admin");
        assert!(meta.announce_only && meta.am_admin());
    }

    #[tokio::test]
    async fn block_contact_parses_blocked_list_mock_http() {
        let body = r#"{"jid":"6281200000001@s.whatsapp.net","blocked":true,"blocked_contacts":[{"jid":"6281200000001@s.whatsapp.net","name":"Kontak Uji","phone":"+62 812-0000-0001","blocked":true}]}"#;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let url = spawn_mock_http(resp.into_bytes()).await;
        let client =
            WahaClient::new(&url, ConnectionKind::Local, "secret-key".into(), None).unwrap();
        let list = client
            .set_contact_blocked("default", "6281200000001@s.whatsapp.net", true)
            .await
            .unwrap();
        assert_eq!(list.len(), 1);
        assert!(list[0].blocked);
    }

    #[tokio::test]
    async fn create_channel_and_invite_preview_mock_http() {
        let body = r#"{"chat_id":"120363000000000003@newsletter","name":"Saluran Uji","description":"Info","subscriber_count":1,"invite_code":"abc"}"#;
        let resp = format!(
            "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let url = spawn_mock_http(resp.into_bytes()).await;
        let client =
            WahaClient::new(&url, ConnectionKind::Local, "secret-key".into(), None).unwrap();
        let channel = client.create_channel("default", "Saluran Uji", "Info").await.unwrap();
        assert_eq!(channel.chat_id, "120363000000000003@newsletter");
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
            request_line
                .starts_with("POST /api/default/chats/628123%40s.whatsapp.net/messages/read "),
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

    #[test]
    fn pairing_phone_and_code_formatting() {
        assert_eq!(
            normalize_pairing_phone("+62 812-3456-7890").unwrap(),
            "6281234567890"
        );
        assert!(normalize_pairing_phone("081234567890").is_err());
        assert!(normalize_pairing_phone("123").is_err());
        assert_eq!(format_pairing_code("abcd1234"), "ABCD-1234");
        assert_eq!(format_pairing_code("ABCD-1234"), "ABCD-1234");
    }

    #[tokio::test]
    async fn request_pairing_code_posts_phone_and_parses_code() {
        let body = r#"{"code":"WXYZ-5678","expiresInSeconds":120}"#;
        let resp = format!(
            "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let url = spawn_mock_http(resp.into_bytes()).await;
        let client =
            WahaClient::new(&url, ConnectionKind::Local, "secret-key".into(), None).unwrap();
        let pc = client
            .request_pairing_code("default", "+62 812-3456-7890")
            .await
            .unwrap();
        assert_eq!(pc.code, "WXYZ-5678");
        assert_eq!(pc.expires_in_secs, Some(120));
    }

    #[tokio::test]
    async fn request_pairing_code_remote_without_endpoint_is_honest() {
        let body = r#"{"error":"not found"}"#;
        let resp = format!(
            "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let url = spawn_mock_http(resp.into_bytes()).await;
        let client =
            WahaClient::new(&url, ConnectionKind::Local, "secret-key".into(), None).unwrap();
        let err = client
            .request_pairing_code("default", "+6281234567890")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("tidak tersedia"), "{err}");
        assert!(err.to_string().contains("QR"), "{err}");
    }

    #[tokio::test]
    async fn chats_page_reads_total_and_has_more_headers() {
        let body = "[]";
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-Total-Count: 250\r\nX-Has-More: true\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let url = spawn_mock_http(resp.into_bytes()).await;
        let client =
            WahaClient::new(&url, ConnectionKind::Local, "secret-key".into(), None).unwrap();
        let page = client
            .list_chats_page_total("acc", "default", 200, 0, None)
            .await
            .unwrap();
        assert_eq!(page.total, Some(250));
        assert!(page.has_more);
    }

    async fn spawn_capture_mock() -> (String, tokio::sync::oneshot::Receiver<String>) {
        spawn_capture_mock_status("200 OK", "{}").await
    }

    async fn spawn_capture_mock_status(
        status_line: &'static str,
        body: &'static str,
    ) -> (String, tokio::sync::oneshot::Receiver<String>) {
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
                let resp = format!(
                    "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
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
        assert!(req.contains("\"session\":\"default\""), "req: {req}");
        // Body JSON tetap mentah: tidak ada %40 di payload reaksi.
        assert!(!req.contains("%40"), "req: {req}");
        assert!(!req.contains("senderJid"), "req: {req}");

        let (url, rx) = spawn_capture_mock().await;
        let client = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        client
            .send_reaction("default", "628@c.us", "m1", Some("628@c.us"), "x", false)
            .await
            .unwrap();
        let req = rx.await.unwrap();
        assert!(req.starts_with("POST /api/react "), "req: {req}");
        assert!(req.contains("\"chatId\":\"628@c.us\""), "req: {req}");
        assert!(req.contains("\"senderJid\":\"628@c.us\""), "req: {req}");
        assert!(req.contains("\"emoji\":\"x\""), "req: {req}");
        assert!(!req.contains("%40"), "req: {req}");
    }

    #[tokio::test]
    async fn presence_typing_archive_delete_endpoints() {
        // subscribe presence: chatId di path ter-encode %40 persis.
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.subscribe_presence("default", "628@c.us").await.unwrap();
        let req = rx.await.unwrap();
        assert!(
            req.starts_with("POST /api/default/presence/628%40c.us/subscribe "),
            "req: {req}"
        );
        assert!(req.ends_with("{}"), "req: {req}");
        // id yang sudah ter-encode tidak menjadi %2540.
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.subscribe_presence("default", "628%40c.us").await.unwrap();
        let req = rx.await.unwrap();
        assert!(
            req.starts_with("POST /api/default/presence/628%40c.us/subscribe "),
            "req: {req}"
        );
        assert!(!req.contains("%2540"), "req: {req}");
        // GET presence chat yang sama.
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.get_presence("default", "628@c.us").await.unwrap();
        assert!(rx
            .await
            .unwrap()
            .starts_with("GET /api/default/presence/628%40c.us "));
        // presence sendiri: tanpa chatId, payload presence mentah.
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.set_own_presence("default", "online").await.unwrap();
        let req = rx.await.unwrap();
        assert!(req.starts_with("POST /api/default/presence "), "req: {req}");
        assert!(req.contains("\"presence\":\"online\""), "req: {req}");
        // start/stop typing: chatId hanya di body JSON, tetap mentah.
        for (typing, endpoint) in [(true, "startTyping"), (false, "stopTyping")] {
            let (url, rx) = spawn_capture_mock().await;
            let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
            c.set_typing("default", "628@c.us", typing).await.unwrap();
            let req = rx.await.unwrap();
            assert!(
                req.starts_with(&format!("POST /api/{endpoint} ")),
                "req: {req}"
            );
            assert!(req.contains("\"session\":\"default\""), "req: {req}");
            assert!(req.contains("\"chatId\":\"628@c.us\""), "req: {req}");
            assert!(!req.contains("%40"), "req: {req}");
        }
        // archive resmi (pribadi) + unarchive (saluran/newsletter).
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.set_chat_archived_remote("default", "628@c.us", true)
            .await
            .unwrap();
        let req = rx.await.unwrap();
        assert!(
            req.starts_with("POST /api/default/chats/628%40c.us/archive "),
            "req: {req}"
        );
        assert!(req.ends_with("{}"), "req: {req}");
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.set_chat_archived_remote("default", "120363000000000002@newsletter", false)
            .await
            .unwrap();
        assert!(rx
            .await
            .unwrap()
            .starts_with("POST /api/default/chats/120363000000000002%40newsletter/unarchive "));
        // delete untuk semua: chatId DAN messageId (mengandung @)
        // sama-sama ter-encode di path.
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.delete_message_for_everyone("default", "628@c.us", "true_628@c.us_AAA")
            .await
            .unwrap();
        assert!(rx
            .await
            .unwrap()
            .starts_with("DELETE /api/default/chats/628%40c.us/messages/true_628%40c.us_AAA "));
    }

    #[test]
    fn encode_path_segment_chat_id_variants() {
        // Nomor/id fiktif mengikuti pola test repo yang sudah ada.
        assert_eq!(
            encode_path_segment("6280000000001@s.whatsapp.net"),
            "6280000000001%40s.whatsapp.net"
        );
        assert_eq!(
            encode_path_segment("120363000000000000@g.us"),
            "120363000000000000%40g.us"
        );
        assert_eq!(
            encode_path_segment("120363000000000002@newsletter"),
            "120363000000000002%40newsletter"
        );
        assert_eq!(
            encode_path_segment("123456789012345@lid"),
            "123456789012345%40lid"
        );
        assert_eq!(
            encode_path_segment("status@broadcast"),
            "status%40broadcast"
        );
        assert_eq!(
            encode_path_segment("true_628@c.us_AAA"),
            "true_628%40c.us_AAA"
        );
    }

    #[test]
    fn encode_path_segment_no_double_encode_and_invalid_percent() {
        // Sudah ter-encode: tetap persis, bukan %2540.
        assert_eq!(
            encode_path_segment("6280000000001%40s.whatsapp.net"),
            "6280000000001%40s.whatsapp.net"
        );
        // Escape valid lain dipertahankan; hex dinormalkan uppercase.
        assert_eq!(encode_path_segment("a%2fb%20c"), "a%2Fb%20c");
        assert_eq!(encode_path_segment("100%25"), "100%25");
        // % yang bukan escape valid di-encode menjadi %25.
        assert_eq!(encode_path_segment("a%zz"), "a%25zz");
        assert_eq!(encode_path_segment("a%4"), "a%254");
        assert_eq!(encode_path_segment("a%"), "a%25");
        assert_eq!(encode_path_segment("a%g1"), "a%25g1");
        // Campuran mentah + ter-encode dalam satu id.
        assert_eq!(encode_path_segment("628@c.us%40x"), "628%40c.us%40x");
    }

    #[test]
    fn encode_path_segment_special_chars_and_unicode() {
        assert_eq!(encode_path_segment("a b+c#d?e/f"), "a%20b%2Bc%23d%3Fe%2Ff");
        assert_eq!(encode_path_segment("a:b;c=d&e"), "a%3Ab%3Bc%3Dd%26e");
        // Unreserved RFC 3986 dibiarkan mentah.
        assert_eq!(encode_path_segment("Az09-._~"), "Az09-._~");
        // Non-ASCII di-encode per byte UTF-8.
        assert_eq!(encode_path_segment("é@x"), "%C3%A9%40x");
        // Segmen dot murni: titiknya ter-encode eksplisit.
        assert_eq!(encode_path_segment("."), "%2E");
        assert_eq!(encode_path_segment(".."), "%2E%2E");
        assert_eq!(encode_path_segment(".hidden"), ".hidden");
    }

    #[test]
    fn build_url_encodes_path_preserves_prefix_and_query() {
        let client = WahaClient::new(
            "http://127.0.0.1:3000/waha/",
            ConnectionKind::Local,
            "k".into(),
            None,
        )
        .unwrap();
        let url = client
            .build_url(
                &[
                    "api",
                    "default",
                    "chats",
                    "6280000000001@s.whatsapp.net",
                    "messages",
                ],
                &[
                    ("limit", "50".to_string()),
                    ("filter", "a@b c+d".to_string()),
                ],
            )
            .unwrap();
        assert_eq!(
            url.path(),
            "/waha/api/default/chats/6280000000001%40s.whatsapp.net/messages"
        );
        // Query tidak dirusak encoding path: nilai terbaca kembali utuh.
        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("limit".to_string(), "50".to_string()),
                ("filter".to_string(), "a@b c+d".to_string()),
            ]
        );
        // Base tanpa prefix/trailing slash berperilaku sama.
        let client = WahaClient::new(
            "http://127.0.0.1:3000",
            ConnectionKind::Local,
            "k".into(),
            None,
        )
        .unwrap();
        let url = client
            .build_url(&["api", "default", "presence", "123456789012345@lid"], &[])
            .unwrap();
        assert_eq!(url.path(), "/api/default/presence/123456789012345%40lid");
        assert!(url.query().is_none());
    }

    #[test]
    fn build_url_rejects_dot_segment() {
        let client = WahaClient::new(
            "http://127.0.0.1:3000",
            ConnectionKind::Local,
            "k".into(),
            None,
        )
        .unwrap();
        for bad in [".", ".."] {
            let err = client
                .build_url(&["api", "default", "chats", bad, "messages"], &[])
                .unwrap_err();
            assert!(matches!(err, WahaClientError::Build(_)), "err: {err:?}");
        }
    }

    #[tokio::test]
    async fn list_messages_group_path_encoded_query_intact() {
        let (url, rx) = spawn_capture_mock_status("200 OK", "[]").await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        let msgs = c
            .list_messages(
                "acc",
                "default",
                "120363000000000000@g.us",
                50,
                Some(1_700_000_000),
            )
            .await
            .unwrap();
        assert!(msgs.is_empty());
        let req = rx.await.unwrap();
        assert!(
            req.starts_with(
                "GET /api/default/chats/120363000000000000%40g.us/messages?limit=50&filter.timestamp.gte=1700000000 "
            ),
            "req: {req}"
        );
    }

    #[tokio::test]
    async fn send_text_body_chat_id_stays_raw() {
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.send_text("default", "6280000000001@s.whatsapp.net", "halo")
            .await
            .unwrap();
        let req = rx.await.unwrap();
        assert!(req.starts_with("POST /api/sendText "), "req: {req}");
        assert!(
            req.contains("\"chatId\":\"6280000000001@s.whatsapp.net\""),
            "req: {req}"
        );
        assert!(!req.contains("%40"), "req: {req}");
    }

    #[tokio::test]
    async fn new_endpoints_http_errors_are_honest_errors() {
        async fn call_case(c: &WahaClient, idx: usize) -> Result<(), WahaClientError> {
            match idx {
                0 => c.subscribe_presence("default", "628@c.us").await,
                1 => c.get_presence("default", "628@c.us").await.map(|_| ()),
                2 => c.set_typing("default", "628@c.us", true).await,
                3 => {
                    c.send_reaction("default", "628@c.us", "true_628@c.us_AAA", None, "x", true)
                        .await
                }
                4 => {
                    c.send_reaction("default", "628@c.us", "m1", Some("628@c.us"), "x", false)
                        .await
                }
                5 => {
                    c.set_chat_archived_remote("default", "628@c.us", true)
                        .await
                }
                6 => c.mark_chat_read("default", "628@c.us").await,
                _ => unreachable!(),
            }
        }
        // 4xx/5xx tidak pernah menjadi sukses palsu; status + pesan
        // error server diteruskan apa adanya.
        for idx in 0..7 {
            for (status_line, code) in [
                ("404 Not Found", 404u16),
                ("500 Internal Server Error", 500),
            ] {
                let (url, rx) =
                    spawn_capture_mock_status(status_line, "{\"error\":\"gagal uji\"}").await;
                let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
                let err = call_case(&c, idx).await.unwrap_err();
                match err {
                    WahaClientError::HttpStatus { status, message } => {
                        assert_eq!(status, code, "case {idx}");
                        assert_eq!(message, "gagal uji", "case {idx}");
                    }
                    other => panic!("case {idx} status {code}: error tak terduga {other:?}"),
                }
                let req = rx.await.unwrap();
                if [0, 1, 5, 6].contains(&idx) {
                    // Endpoint ber-chatId di path: tetap ter-encode
                    // juga pada jalur error.
                    assert!(req.contains("628%40c.us"), "case {idx} req: {req}");
                } else {
                    // Typing/reaksi: chatId/messageId mentah di body.
                    assert!(req.contains("628@c.us"), "case {idx} req: {req}");
                    assert!(!req.contains("%40"), "case {idx} req: {req}");
                }
            }
        }
        // 401/403 dipetakan ke varian khususnya, bukan sukses.
        let (url, _rx) = spawn_capture_mock_status("403 Forbidden", "{}").await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        let err = c
            .set_chat_archived_remote("default", "628@c.us", true)
            .await
            .unwrap_err();
        assert!(matches!(err, WahaClientError::Forbidden), "err: {err:?}");
        let (url, _rx) = spawn_capture_mock_status("401 Unauthorized", "{}").await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        let err = c
            .subscribe_presence("default", "628@c.us")
            .await
            .unwrap_err();
        assert!(matches!(err, WahaClientError::Unauthorized), "err: {err:?}");
    }


    #[tokio::test]
    async fn message_ops_endpoints() {
        // edit PUT resmi
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.edit_message("default", "628@c.us", "M1", "baru").await.unwrap();
        let req = rx.await.unwrap();
        assert!(req.starts_with("PUT /api/default/chats/628%40c.us/messages/M1 "), "req: {req}");
        assert!(req.contains("\"text\":\"baru\""), "req: {req}");
        // delete-for-me embedded saja; remote jujur error tanpa request
        let (url, rx) = spawn_capture_mock().await;
        let c = WahaClient::new(&url, ConnectionKind::Local, "k".into(), None).unwrap();
        c.delete_message_for_me("default", "628@c.us", "M1", false).await.unwrap();
        assert!(rx.await.unwrap().starts_with("POST /api/default/chats/628%40c.us/messages/M1/delete-for-me "));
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
        assert!(req.starts_with("POST /api/default/chats/628%40c.us/messages/M1/pin "), "req: {req}");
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
        // Probe WAHA resmi ke port tertutup gagal: terbatas, bukan
        // klaim optimistis archive/presence.
        let remote = client.fetch_capabilities(true).await;
        assert_eq!(remote, EngineCapabilities::limited_remote_unknown());
        assert!(remote.remote_waha && !remote.archive_remote && !remote.presence);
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
