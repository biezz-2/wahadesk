use crate::provider::ToolDefinition;
use crate::redact::detect_hidden_characters;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};

/// F9: Tool permission mode configured per tool in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolMode {
    Off,
    Ask,
    Auto,
}

impl ToolMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Ask => "ask",
            Self::Auto => "auto",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Self::Auto,
            "ask" => Self::Ask,
            _ => Self::Off,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolCategory {
    Read,
    Draft,
    Local,
    Write,
    External,
}

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub category: ToolCategory,
    pub default_mode: ToolMode,
    pub description: &'static str,
    pub taints_session: bool,
    pub is_outbound_send: bool,
    pub schema: Value,
}

/// Complete registry of ALL 18 permitted tools (`T01`..`T18`).
/// Forbidden destructive actions (delete message/chat, manage group members / leave group,
/// block contact, post status, place call, open URL, read arbitrary filesystem, run shell command,
/// or modify assistant policy) are INTENTIONALLY ABSENT from this registry!
pub fn all_tool_specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            id: "T01",
            name: "list_chats",
            category: ToolCategory::Read,
            default_mode: ToolMode::Auto,
            description: "Daftar obrolan dalam cakupan (nama, unread, label; tanpa chat terkunci).",
            taints_session: true,
            is_outbound_send: false,
            schema: json!({"type":"object","properties":{"limit":{"type":"integer"},"only_unread":{"type":"boolean"}}}),
        },
        ToolSpec {
            id: "T02",
            name: "search_messages",
            category: ToolCategory::Read,
            default_mode: ToolMode::Auto,
            description: "Cari pesan FTS lintas obrolan dalam cakupan dengan filter pengirim, tanggal, jenis.",
            taints_session: true,
            is_outbound_send: false,
            schema: json!({"type":"object","properties":{"query":{"type":"string"},"chat_id":{"type":"string"},"limit":{"type":"integer"}},"required":["query"]}),
        },
        ToolSpec {
            id: "T03",
            name: "read_messages",
            category: ToolCategory::Read,
            default_mode: ToolMode::Auto,
            description: "Baca pesan dari satu obrolan dalam cakupan (maksimum 200 per panggilan).",
            taints_session: true,
            is_outbound_send: false,
            schema: json!({"type":"object","properties":{"chat_id":{"type":"string"},"limit":{"type":"integer"}},"required":["chat_id"]}),
        },
        ToolSpec {
            id: "T04",
            name: "get_unread",
            category: ToolCategory::Read,
            default_mode: ToolMode::Auto,
            description: "Ambil ringkasan pesan belum dibaca tanpa menandai terbaca.",
            taints_session: true,
            is_outbound_send: false,
            schema: json!({"type":"object","properties":{"limit":{"type":"integer"}}}),
        },
        ToolSpec {
            id: "T05",
            name: "get_chat_info",
            category: ToolCategory::Read,
            default_mode: ToolMode::Auto,
            description: "Informasi kontak, grup, deskripsi, dan daftar anggota dalam cakupan.",
            taints_session: true,
            is_outbound_send: false,
            schema: json!({"type":"object","properties":{"chat_id":{"type":"string"}},"required":["chat_id"]}),
        },
        ToolSpec {
            id: "T06",
            name: "list_media",
            category: ToolCategory::Read,
            default_mode: ToolMode::Auto,
            description: "Daftar metadata dokumen, media, dan tautan dalam cakupan.",
            taints_session: true,
            is_outbound_send: false,
            schema: json!({"type":"object","properties":{"chat_id":{"type":"string"},"tab":{"type":"string","enum":["media","documents","links"]},"query":{"type":"string"}}}),
        },
        ToolSpec {
            id: "T07",
            name: "read_document",
            category: ToolCategory::Read,
            default_mode: ToolMode::Off,
            description: "Ekstrak teks dari dokumen PDF, DOCX, atau XLSX dalam cakupan.",
            taints_session: true,
            is_outbound_send: false,
            schema: json!({"type":"object","properties":{"message_id":{"type":"string"}},"required":["message_id"]}),
        },
        ToolSpec {
            id: "T08",
            name: "view_image",
            category: ToolCategory::Read,
            default_mode: ToolMode::Off,
            description: "Kirim gambar dari obrolan dalam cakupan ke penyedia vision.",
            taints_session: true,
            is_outbound_send: false,
            schema: json!({"type":"object","properties":{"message_id":{"type":"string"}},"required":["message_id"]}),
        },
        ToolSpec {
            id: "T09",
            name: "transcribe_voice",
            category: ToolCategory::Read,
            default_mode: ToolMode::Off,
            description: "Transkripsi pesan suara lewat endpoint transkripsi atau Whisper lokal.",
            taints_session: true,
            is_outbound_send: false,
            schema: json!({"type":"object","properties":{"message_id":{"type":"string"}},"required":["message_id"]}),
        },
        ToolSpec {
            id: "T10",
            name: "draft_reply",
            category: ToolCategory::Draft,
            default_mode: ToolMode::Auto,
            description: "Mengisi kolom ketik (composer) dengan draf balasan tanpa mengirim.",
            taints_session: false,
            is_outbound_send: false,
            schema: json!({"type":"object","properties":{"chat_id":{"type":"string"},"body":{"type":"string"}},"required":["chat_id","body"]}),
        },
        ToolSpec {
            id: "T11",
            name: "create_reminder",
            category: ToolCategory::Local,
            default_mode: ToolMode::Ask,
            description: "Buat pengingat lokal di WahaDesk dengan waktu zona lokal.",
            taints_session: false,
            is_outbound_send: false,
            schema: json!({"type":"object","properties":{"title":{"type":"string"},"due_iso":{"type":"string"},"chat_id":{"type":"string"}},"required":["title","due_iso"]}),
        },
        ToolSpec {
            id: "T12",
            name: "organize_chat",
            category: ToolCategory::Write,
            default_mode: ToolMode::Off,
            description: "Atur arsip, pin, mute, favorit, atau label pada satu obrolan.",
            taints_session: false,
            is_outbound_send: false,
            schema: json!({"type":"object","properties":{"chat_id":{"type":"string"},"action":{"type":"string"},"value":{}},"required":["chat_id","action"]}),
        },
        ToolSpec {
            id: "T13",
            name: "mark_read",
            category: ToolCategory::Write,
            default_mode: ToolMode::Off,
            description: "Menandai obrolan sebagai sudah dibaca (mengirim tanda dibaca).",
            taints_session: false,
            is_outbound_send: false,
            schema: json!({"type":"object","properties":{"chat_id":{"type":"string"}},"required":["chat_id"]}),
        },
        ToolSpec {
            id: "T14",
            name: "react_message",
            category: ToolCategory::Write,
            default_mode: ToolMode::Off,
            description: "Kirim reaksi emoji pada satu pesan.",
            taints_session: false,
            is_outbound_send: true,
            schema: json!({"type":"object","properties":{"chat_id":{"type":"string"},"message_id":{"type":"string"},"emoji":{"type":"string"}},"required":["chat_id","message_id","emoji"]}),
        },
        ToolSpec {
            id: "T15",
            name: "send_message",
            category: ToolCategory::Write,
            default_mode: ToolMode::Off,
            description: "Kirim satu pesan teks atau balas-kutip ke satu penerima (tanpa broadcast).",
            taints_session: false,
            is_outbound_send: true,
            schema: json!({"type":"object","properties":{"chat_id":{"type":"string"},"body":{"type":"string"},"reply_to_id":{"type":"string"}},"required":["chat_id","body"]}),
        },
        ToolSpec {
            id: "T16",
            name: "send_file",
            category: ToolCategory::Write,
            default_mode: ToolMode::Off,
            description: "Kirim berkas pilihan pengguna atau media chat dalam cakupan ke satu penerima.",
            taints_session: false,
            is_outbound_send: true,
            schema: json!({"type":"object","properties":{"chat_id":{"type":"string"},"file_ref":{"type":"string"},"caption":{"type":"string"}},"required":["chat_id","file_ref"]}),
        },
        ToolSpec {
            id: "T17",
            name: "schedule_message",
            category: ToolCategory::Write,
            default_mode: ToolMode::Off,
            description: "Jadwalkan pengiriman satu pesan (terkirim hanya bila WahaDesk berjalan).",
            taints_session: false,
            is_outbound_send: true,
            schema: json!({"type":"object","properties":{"chat_id":{"type":"string"},"body":{"type":"string"},"send_at_unix":{"type":"integer"}},"required":["chat_id","body","send_at_unix"]}),
        },
        ToolSpec {
            id: "T18",
            name: "web_search",
            category: ToolCategory::External,
            default_mode: ToolMode::Off,
            description: "Pencarian web opsional — HANYA diizinkan pada sesi yang BELUM membaca isi chat.",
            taints_session: true,
            is_outbound_send: false,
            schema: json!({"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}),
        },
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScopeKind {
    ActiveChat,
    SelectedChats,
    AllChats,
}

/// F9-S05 & D9: Chat visibility scope with mandatory hard exclusions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssistantScope {
    pub kind: ScopeKind,
    pub active_chat_id: Option<String>,
    pub selected_chat_ids: HashSet<String>,
    pub excluded_chat_ids: HashSet<String>,
    /// Recipients explicitly allowlisted for untainted direct-command `Auto` sends (F9-S02).
    pub send_allowlist: HashSet<String>,
}

impl Default for AssistantScope {
    fn default() -> Self {
        Self {
            kind: ScopeKind::ActiveChat,
            active_chat_id: None,
            selected_chat_ids: HashSet::new(),
            excluded_chat_ids: HashSet::new(),
            send_allowlist: HashSet::new(),
        }
    }
}

impl AssistantScope {
    /// F9-S05 & D9: Hard code-enforced check whether a chat may be read by the assistant.
    /// Locked chats and Advanced Chat Privacy chats are ALWAYS excluded unconditionally!
    pub fn can_read_chat(
        &self,
        chat_id: &str,
        is_locked: bool,
        has_advanced_privacy: bool,
    ) -> bool {
        if is_locked || has_advanced_privacy || self.excluded_chat_ids.contains(chat_id) {
            return false;
        }
        match self.kind {
            ScopeKind::ActiveChat => self.active_chat_id.as_deref() == Some(chat_id),
            ScopeKind::SelectedChats => self.selected_chat_ids.contains(chat_id),
            ScopeKind::AllChats => true,
        }
    }

    /// F9-S05 & D9: Hard check whether a single message may be read (blocks view-once & expired ephemeral).
    pub fn can_read_message(
        &self,
        is_view_once: bool,
        expires_at: Option<i64>,
        now_unix: i64,
    ) -> bool {
        if is_view_once {
            return false;
        }
        if let Some(exp) = expires_at {
            if exp <= now_unix {
                return false;
            }
        }
        true
    }
}

/// F9-S03: Structured human-in-the-loop approval request displayed in the UI approval card.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub id: String,
    pub tool_name: String,
    pub recipient_name: String,
    pub recipient_number: String,
    pub chat_id: String,
    /// Full, untruncated message content.
    pub full_body: String,
    /// True if zero-width / bidi spoofing characters were detected in `full_body`.
    pub has_hidden_chars: bool,
    pub hidden_char_count: usize,
    pub source_chat: Option<String>,
    pub tainted_reason: Option<String>,
    pub raw_args: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyDecision {
    AllowAuto,
    RequireApproval { reason: String },
    Deny { reason: String },
}

/// F9-S01..F9-S10: Code-enforced security policy engine (NEVER delegated to LLM prompt!).
#[derive(Debug, Clone)]
pub struct SecurityPolicyEngine {
    pub assistant_enabled: bool,
    pub kill_switch_active: bool,
    pub redaction_enabled: bool,
    pub tool_modes: HashMap<String, ToolMode>,
    pub scope: AssistantScope,
    /// F9-S02: Once ANY untrusted content (chat, contact name, doc, web) enters the session,
    /// `session_tainted` becomes `true` and ALL write tools REQUIRE human confirmation.
    pub session_tainted: bool,
    pub session_read_chat_content: bool,
    /// F9-S04: Sliding window timestamps for outbound send rate limits (5/min, 30/day).
    recent_sends: VecDeque<i64>,
    pub max_sends_per_minute: usize,
    pub max_sends_per_day: usize,
}

impl Default for SecurityPolicyEngine {
    fn default() -> Self {
        let mut tool_modes = HashMap::new();
        for spec in all_tool_specs() {
            tool_modes.insert(spec.name.to_string(), spec.default_mode);
        }
        Self {
            assistant_enabled: false, // D2: Assistant OFF by default
            kill_switch_active: false,
            redaction_enabled: true, // F9-S07: Redaction ON by default
            tool_modes,
            scope: AssistantScope::default(),
            session_tainted: false,
            session_read_chat_content: false,
            recent_sends: VecDeque::new(),
            max_sends_per_minute: 5,
            max_sends_per_day: 30,
        }
    }
}

impl SecurityPolicyEngine {
    pub fn mark_tainted(&mut self, from_chat_content: bool) {
        self.session_tainted = true;
        if from_chat_content {
            self.session_read_chat_content = true;
        }
    }

    pub fn trigger_kill_switch(&mut self) {
        self.kill_switch_active = true;
        self.assistant_enabled = false;
    }

    pub fn set_tool_mode(&mut self, tool_name: &str, mode: ToolMode) {
        self.tool_modes.insert(tool_name.to_string(), mode);
    }

    pub fn mode_of(&self, tool_name: &str) -> ToolMode {
        self.tool_modes
            .get(tool_name)
            .copied()
            .unwrap_or(ToolMode::Off)
    }

    /// F9-S09: Returns ONLY enabled tools (`mode != Off`) to send in the model's `tools` payload.
    /// Disabled tools are omitted completely from the LLM request!
    /// Also omits `web_search` (`T18`) once the session has read chat content!
    pub fn active_tool_definitions(&self) -> Vec<ToolDefinition> {
        if !self.assistant_enabled || self.kill_switch_active {
            return Vec::new();
        }
        all_tool_specs()
            .into_iter()
            .filter(|spec| {
                let mode = self.mode_of(spec.name);
                if mode == ToolMode::Off {
                    return false;
                }
                if spec.name == "web_search" && self.session_read_chat_content {
                    return false;
                }
                true
            })
            .map(|spec| ToolDefinition {
                name: spec.name.to_string(),
                description: spec.description.to_string(),
                input_schema: spec.schema,
            })
            .collect()
    }

    /// Evaluates whether a tool call may run automatically, requires human approval, or is denied.
    pub fn evaluate_tool_call(
        &mut self,
        tool_name: &str,
        args: &Value,
        now_unix: i64,
    ) -> PolicyDecision {
        if !self.assistant_enabled || self.kill_switch_active {
            return PolicyDecision::Deny {
                reason: "Asisten sedang dimatikan atau dihentikan (Kill Switch aktif).".into(),
            };
        }

        let Some(spec) = all_tool_specs().into_iter().find(|s| s.name == tool_name) else {
            return PolicyDecision::Deny {
                reason: format!("Alat '{tool_name}' tidak diizinkan dalam daftar resmi WahaDesk."),
            };
        };

        let mode = self.mode_of(tool_name);
        if mode == ToolMode::Off {
            return PolicyDecision::Deny {
                reason: format!("Alat '{tool_name}' berstatus Mati di Setelan."),
            };
        }

        // T18 web_search hard block once chat content has been loaded in this session
        if tool_name == "web_search" && self.session_read_chat_content {
            return PolicyDecision::Deny {
                reason: "web_search diblokir karena sesi ini sudah memuat isi obrolan pribadi."
                    .into(),
            };
        }

        // F9-S04: Single recipient only (block arrays / comma-separated broadcast targets)
        if spec.is_outbound_send {
            if args.get("recipients").is_some()
                || args.get("chat_ids").is_some()
                || args
                    .get("chat_id")
                    .and_then(|v| v.as_str())
                    .map(|s| s.contains(',') || s.contains(';'))
                    .unwrap_or(false)
            {
                return PolicyDecision::Deny {
                    reason: "Pengiriman massal/broadcast dilarang keras (hanya 1 penerima per panggilan)."
                        .into(),
                };
            }

            // Enforce 5/min and 30/day sliding window limits
            self.prune_send_window(now_unix);
            let last_min = self
                .recent_sends
                .iter()
                .filter(|&&ts| now_unix - ts < 60)
                .count();
            if last_min >= self.max_sends_per_minute {
                return PolicyDecision::Deny {
                    reason: format!(
                        "Batas kirim tercapai: maksimum {} pesan per menit (F9-S04).",
                        self.max_sends_per_minute
                    ),
                };
            }
            if self.recent_sends.len() >= self.max_sends_per_day {
                return PolicyDecision::Deny {
                    reason: format!(
                        "Batas kirim harian tercapai: maksimum {} pesan per hari (F9-S04).",
                        self.max_sends_per_day
                    ),
                };
            }
        }

        // F9-S02: TAINT ENFORCEMENT — once ANY untrusted data has entered this session,
        // EVERY Write tool MUST demand human confirmation even if configured to `Auto`!
        if spec.category == ToolCategory::Write {
            if self.session_tainted {
                return PolicyDecision::RequireApproval {
                    reason: "Sesi memuat data obrolan tak tepercaya (tainted): konfirmasi manusia wajib."
                        .into(),
                };
            }
            if mode == ToolMode::Ask {
                return PolicyDecision::RequireApproval {
                    reason: "Mode alat ini diatur ke 'Tanya sebelum menjalankan'.".into(),
                };
            }
            // Even when untainted AND mode == Auto, outbound send requires recipient in allowlist!
            if spec.is_outbound_send {
                let target = args.get("chat_id").and_then(|v| v.as_str()).unwrap_or("");
                if !self.scope.send_allowlist.contains(target) {
                    return PolicyDecision::RequireApproval {
                        reason: "Penerima tidak ada dalam daftar izin kirim otomatis (F9-S02)."
                            .into(),
                    };
                }
            }
            return PolicyDecision::AllowAuto;
        }

        match mode {
            ToolMode::Auto => PolicyDecision::AllowAuto,
            ToolMode::Ask => PolicyDecision::RequireApproval {
                reason: "Mode alat diatur ke Tanya.".into(),
            },
            ToolMode::Off => PolicyDecision::Deny {
                reason: "Alat nonaktif.".into(),
            },
        }
    }

    pub fn record_outbound_send(&mut self, now_unix: i64) {
        self.prune_send_window(now_unix);
        self.recent_sends.push_back(now_unix);
    }

    fn prune_send_window(&mut self, now_unix: i64) {
        while let Some(&front) = self.recent_sends.front() {
            if now_unix - front >= 86_400 {
                self.recent_sends.pop_front();
            } else {
                break;
            }
        }
    }

    /// Builds an F9-S03 ApprovalRequest inspecting hidden characters and displaying full untruncated content.
    #[allow(clippy::too_many_arguments)]
    pub fn build_approval_request(
        &self,
        id: impl Into<String>,
        tool_name: &str,
        recipient_name: impl Into<String>,
        recipient_number: impl Into<String>,
        chat_id: impl Into<String>,
        full_body: impl Into<String>,
        source_chat: Option<String>,
        raw_args: Value,
    ) -> ApprovalRequest {
        let body = full_body.into();
        let hidden = detect_hidden_characters(&body);
        ApprovalRequest {
            id: id.into(),
            tool_name: tool_name.to_string(),
            recipient_name: recipient_name.into(),
            recipient_number: recipient_number.into(),
            chat_id: chat_id.into(),
            full_body: body,
            has_hidden_chars: !hidden.is_empty(),
            hidden_char_count: hidden.len(),
            source_chat,
            tainted_reason: if self.session_tainted {
                Some(
                    "Sesi memuat konten chat tak tepercaya (proteksi prompt injection aktif)."
                        .into(),
                )
            } else {
                None
            },
            raw_args,
        }
    }
}
