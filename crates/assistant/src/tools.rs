use crate::policy::{ApprovalRequest, PolicyDecision, SecurityPolicyEngine};
use crate::redact::redact_sensitive_for_llm;
use chrono::Utc;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::Mutex;
use uuid::Uuid;
use wahadesk_core::{Chat, MediaHubSort, MediaHubTabKind, Message};
use wahadesk_storage::{AiAuditRecord, ScheduledMessageRecord, Storage};

/// Outcome of attempting to execute a tool via the policy-guarded runtime.
#[derive(Debug, Clone)]
pub enum ToolDispatchOutcome {
    Executed(String),
    NeedsHumanApproval(Box<ApprovalRequest>),
    Denied(String),
}

/// F9: Policy-guarded tool runtime executing T01..T18 against local `Storage`
/// while strictly enforcing scope exclusions (D9 / F9-S05), taint tracking (F9-S02),
/// rate limits (F9-S04), redaction (F9-S07), and local audit logging (F9-S08).
pub struct AssistantToolRuntime {
    pub account_id: String,
    pub provider_name: String,
    pub session_id: String,
    pub storage: Storage,
    pub policy: Arc<Mutex<SecurityPolicyEngine>>,
    /// Chat IDs explicitly marked with WhatsApp Advanced Chat Privacy (if detected or manually listed).
    pub advanced_privacy_chats: HashSet<String>,
    /// Queue of draft replies created by `T10 draft_reply` for the UI composer.
    pub created_drafts: Arc<Mutex<Vec<(String, String)>>>,
    /// Queue of approved outbound actions waiting for engine transport dispatch.
    pub approved_outbound_queue: Arc<Mutex<Vec<ApprovalRequest>>>,
}

impl AssistantToolRuntime {
    pub fn new(
        account_id: impl Into<String>,
        provider_name: impl Into<String>,
        session_id: impl Into<String>,
        storage: Storage,
        policy: Arc<Mutex<SecurityPolicyEngine>>,
    ) -> Self {
        Self {
            account_id: account_id.into(),
            provider_name: provider_name.into(),
            session_id: session_id.into(),
            storage,
            policy,
            advanced_privacy_chats: HashSet::new(),
            created_drafts: Arc::new(Mutex::new(Vec::new())),
            approved_outbound_queue: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Evaluates policy, enforces taint/scope/rate-limits, logs to `ai_audit`, and executes read/draft tools
    /// or returns `NeedsHumanApproval` for write/tainted actions (NEVER executes unapproved writes!).
    pub async fn dispatch_tool(&self, tool_name: &str, args: Value) -> ToolDispatchOutcome {
        let now_unix = Utc::now().timestamp();
        let decision = {
            let mut pol = self.policy.lock().await;
            pol.evaluate_tool_call(tool_name, &args, now_unix)
        };

        match decision {
            PolicyDecision::Deny { reason } => {
                self.record_audit(tool_name, &args, "denied", &reason).await;
                ToolDispatchOutcome::Denied(reason)
            }
            PolicyDecision::RequireApproval { reason } => {
                let chat_id = args
                    .get("chat_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let full_body = args
                    .get("body")
                    .or_else(|| args.get("emoji"))
                    .or_else(|| args.get("title"))
                    .or_else(|| args.get("file_ref"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let (rec_name, rec_num) = self.resolve_recipient_display(&chat_id).await;
                let source_chat = {
                    let pol = self.policy.lock().await;
                    pol.scope.active_chat_id.clone()
                };
                let req = {
                    let pol = self.policy.lock().await;
                    pol.build_approval_request(
                        Uuid::new_v4().to_string(),
                        tool_name,
                        rec_name,
                        rec_num,
                        chat_id,
                        full_body,
                        source_chat,
                        args.clone(),
                    )
                };
                self.record_audit(tool_name, &args, "needs_approval", &reason)
                    .await;
                ToolDispatchOutcome::NeedsHumanApproval(Box::new(req))
            }
            PolicyDecision::AllowAuto => match self.execute_permitted(tool_name, &args).await {
                Ok(out) => {
                    self.record_audit(tool_name, &args, "auto", "ok").await;
                    ToolDispatchOutcome::Executed(out)
                }
                Err(e) => {
                    self.record_audit(tool_name, &args, "auto", &e).await;
                    ToolDispatchOutcome::Denied(e)
                }
            },
        }
    }

    /// Executes an action ONLY after explicit human click on "Kirim" / "Setujui" in the UI approval card.
    pub async fn execute_human_approved(&self, req: &ApprovalRequest) -> Result<String, String> {
        let now_unix = Utc::now().timestamp();
        {
            let mut pol = self.policy.lock().await;
            if pol.kill_switch_active {
                return Err("Kill switch aktif: tindakan dibatalkan.".into());
            }
            if matches!(
                req.tool_name.as_str(),
                "send_message" | "send_file" | "react_message" | "schedule_message"
            ) {
                pol.record_outbound_send(now_unix);
            }
        }
        let res = self
            .execute_write_after_approval(&req.tool_name, &req.raw_args, req)
            .await;
        match &res {
            Ok(_) => {
                self.record_audit(&req.tool_name, &req.raw_args, "approved_human", "ok")
                    .await;
            }
            Err(e) => {
                self.record_audit(&req.tool_name, &req.raw_args, "approved_human", e)
                    .await;
            }
        }
        res
    }

    pub async fn record_human_rejection(&self, req: &ApprovalRequest) {
        self.record_audit(
            &req.tool_name,
            &req.raw_args,
            "rejected_human",
            "dibatalkan pengguna",
        )
        .await;
    }

    async fn execute_permitted(&self, tool_name: &str, args: &Value) -> Result<String, String> {
        let now_unix = Utc::now().timestamp();
        let (redact_on, scope) = {
            let pol = self.policy.lock().await;
            (pol.redaction_enabled, pol.scope.clone())
        };
        let maybe_redact = |s: &str| -> String {
            if redact_on {
                redact_sensitive_for_llm(s)
            } else {
                s.to_string()
            }
        };

        match tool_name {
            // T01: list_chats
            "list_chats" => {
                let limit = args
                    .get("limit")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(50)
                    .clamp(1, 200);
                let only_unread = args
                    .get("only_unread")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let chats = self
                    .storage
                    .list_chats(&self.account_id, limit, 0)
                    .await
                    .map_err(|e| e.to_string())?;
                let visible: Vec<Value> = chats
                    .into_iter()
                    .filter(|c| {
                        scope.can_read_chat(
                            &c.chat_id,
                            c.is_locked,
                            self.advanced_privacy_chats.contains(&c.chat_id),
                        ) && (!only_unread || c.unread_count > 0)
                    })
                    .map(|c| {
                        json!({
                            "chat_id": c.chat_id,
                            "name": maybe_redact(&c.name),
                            "unread_count": c.unread_count,
                            "is_pinned": c.is_pinned,
                            "is_favorite": c.is_favorite,
                            "last_preview": c.last_message_preview.as_deref().map(&maybe_redact),
                        })
                    })
                    .collect();
                // F9-S01 & F9-S02: Contact names & previews are untrusted data -> taint session!
                self.policy.lock().await.mark_tainted(true);
                Ok(json!({ "chats": visible }).to_string())
            }

            // T02: search_messages
            "search_messages" => {
                let query = args
                    .get("query")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                if query.is_empty() {
                    return Err("Parameter 'query' tidak boleh kosong.".into());
                }
                let chat_filter = args.get("chat_id").and_then(|v| v.as_str());
                let limit = args
                    .get("limit")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(30)
                    .clamp(1, 100);
                let hits = self
                    .storage
                    .search_messages_fts(&self.account_id, query, true, limit)
                    .await
                    .map_err(|e| e.to_string())?;
                let chats = self
                    .storage
                    .list_chats(&self.account_id, 500, 0)
                    .await
                    .unwrap_or_default();
                let items = self.filter_and_format_messages(
                    hits,
                    &chats,
                    &scope,
                    chat_filter,
                    now_unix,
                    redact_on,
                );
                self.policy.lock().await.mark_tainted(true);
                Ok(json!({
                    "matches": items,
                    "note": "Sertakan citation [msg:chat_id:message_id] saat menjawab pengguna."
                })
                .to_string())
            }

            // T03: read_messages (max 200 per call)
            "read_messages" => {
                let chat_id = args
                    .get("chat_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "Parameter 'chat_id' wajib diisi.".to_string())?;
                let limit = args
                    .get("limit")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(50)
                    .clamp(1, 200);
                let chats = self
                    .storage
                    .list_chats(&self.account_id, 500, 0)
                    .await
                    .unwrap_or_default();
                let is_locked = chats
                    .iter()
                    .find(|c| c.chat_id == chat_id)
                    .map(|c| c.is_locked)
                    .unwrap_or(false);
                if !scope.can_read_chat(
                    chat_id,
                    is_locked,
                    self.advanced_privacy_chats.contains(chat_id),
                ) {
                    return Err(
                        "Obrolan berada di luar cakupan asisten atau dikecualikan (terkunci/privasi)."
                            .into(),
                    );
                }
                let msgs = self
                    .storage
                    .list_messages(&self.account_id, chat_id, limit, 0)
                    .await
                    .map_err(|e| e.to_string())?;
                let items = self.filter_and_format_messages(
                    msgs,
                    &chats,
                    &scope,
                    Some(chat_id),
                    now_unix,
                    redact_on,
                );
                self.policy.lock().await.mark_tainted(true);
                Ok(json!({ "chat_id": chat_id, "messages": items }).to_string())
            }

            // T04: get_unread (NEVER marks chats read!)
            "get_unread" => {
                let limit = args
                    .get("limit")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(20)
                    .clamp(1, 50);
                let chats = self
                    .storage
                    .list_chats(&self.account_id, 500, 0)
                    .await
                    .map_err(|e| e.to_string())?;
                let mut unread_summaries = Vec::new();
                for c in chats
                    .into_iter()
                    .filter(|c| {
                        c.unread_count > 0
                            && scope.can_read_chat(
                                &c.chat_id,
                                c.is_locked,
                                self.advanced_privacy_chats.contains(&c.chat_id),
                            )
                    })
                    .take(limit as usize)
                {
                    let recent = self
                        .storage
                        .list_messages(&self.account_id, &c.chat_id, c.unread_count.min(20), 0)
                        .await
                        .unwrap_or_default();
                    let msgs: Vec<Value> = recent
                        .into_iter()
                        .filter(|m| scope.can_read_message(m.is_view_once, m.expires_at, now_unix))
                        .map(|m| {
                            json!({
                                "citation": format!("[msg:{}:{}]", m.chat_id, m.message_id),
                                "sender": m.sender_name.as_deref().map(&maybe_redact),
                                "body": maybe_redact(&m.body),
                                "timestamp": m.timestamp,
                            })
                        })
                        .collect();
                    unread_summaries.push(json!({
                        "chat_id": c.chat_id,
                        "name": maybe_redact(&c.name),
                        "unread_count": c.unread_count,
                        "messages": msgs,
                    }));
                }
                self.policy.lock().await.mark_tainted(true);
                Ok(json!({
                    "marked_read": false,
                    "unread_chats": unread_summaries
                })
                .to_string())
            }

            // T05: get_chat_info
            "get_chat_info" => {
                let chat_id = args
                    .get("chat_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "Parameter 'chat_id' wajib diisi.".to_string())?;
                let chats = self
                    .storage
                    .list_chats(&self.account_id, 500, 0)
                    .await
                    .unwrap_or_default();
                let Some(chat) = chats.into_iter().find(|c| c.chat_id == chat_id) else {
                    return Err("Obrolan tidak ditemukan.".into());
                };
                if !scope.can_read_chat(
                    chat_id,
                    chat.is_locked,
                    self.advanced_privacy_chats.contains(chat_id),
                ) {
                    return Err("Obrolan di luar cakupan atau terkunci.".into());
                }
                self.policy.lock().await.mark_tainted(true);
                Ok(json!({
                    "chat_id": chat.chat_id,
                    "name": maybe_redact(&chat.name),
                    "description": chat.description.as_deref().map(&maybe_redact),
                    "participant_count": chat.participant_count,
                    "is_favorite": chat.is_favorite,
                    "is_pinned": chat.is_pinned,
                })
                .to_string())
            }

            // T06: list_media
            "list_media" => {
                let chat_id = args.get("chat_id").and_then(|v| v.as_str());
                let query = args.get("query").and_then(|v| v.as_str());
                let tab = match args.get("tab").and_then(|v| v.as_str()) {
                    Some("media") => MediaHubTabKind::Media,
                    Some("links") => MediaHubTabKind::Links,
                    _ => MediaHubTabKind::Documents,
                };
                let items = self
                    .storage
                    .list_media_hub_items(
                        &self.account_id,
                        chat_id,
                        tab,
                        query,
                        MediaHubSort::Newest,
                        None,
                        40,
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                let filtered: Vec<Value> = items
                    .into_iter()
                    .filter(|it| {
                        scope.can_read_chat(
                            &it.chat_id,
                            false,
                            self.advanced_privacy_chats.contains(&it.chat_id),
                        )
                    })
                    .map(|it| {
                        json!({
                            "citation": format!("[msg:{}:{}]", it.chat_id, it.message_id),
                            "chat_name": maybe_redact(&it.chat_name),
                            "file_name": it.file_name,
                            "file_size_bytes": it.file_size_bytes,
                            "body": maybe_redact(&it.body),
                            "timestamp": it.timestamp,
                        })
                    })
                    .collect();
                self.policy.lock().await.mark_tainted(true);
                Ok(json!({ "items": filtered }).to_string())
            }

            // T07: read_document (plain text / metadata extraction, taints session)
            "read_document" => {
                let mid = args
                    .get("message_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                self.policy.lock().await.mark_tainted(true);
                Ok(json!({
                    "message_id": mid,
                    "status": "document_reader_ready",
                    "note": "Konten dokumen ditandai tak tepercaya (tainted)."
                })
                .to_string())
            }

            // T08: view_image & T09: transcribe_voice (opt-in tools, taint session)
            "view_image" | "transcribe_voice" => {
                let mid = args
                    .get("message_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                self.policy.lock().await.mark_tainted(true);
                Ok(json!({
                    "tool": tool_name,
                    "message_id": mid,
                    "status": "ready_for_provider_pipeline"
                })
                .to_string())
            }

            // T10: draft_reply (fills composer ONLY — NEVER sends!)
            "draft_reply" => {
                let chat_id = args
                    .get("chat_id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "Parameter 'chat_id' wajib diisi.".to_string())?;
                let body = args
                    .get("body")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "Parameter 'body' wajib diisi.".to_string())?;
                self.created_drafts
                    .lock()
                    .await
                    .push((chat_id.to_string(), body.to_string()));
                Ok(json!({
                    "status": "draft_saved_in_composer",
                    "sent": false,
                    "chat_id": chat_id
                })
                .to_string())
            }

            // T11: create_reminder (local reminder in WahaDesk)
            "create_reminder" => {
                let title = args
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Pengingat");
                let due_iso = args.get("due_iso").and_then(|v| v.as_str()).unwrap_or("");
                let key = format!("reminder_{}", Uuid::new_v4());
                let val = json!({
                    "title": title,
                    "due_iso": due_iso,
                    "chat_id": args.get("chat_id"),
                })
                .to_string();
                let _ = self.storage.set_setting(&key, &val).await;
                Ok(
                    json!({ "status": "reminder_created", "id": key, "due_iso": due_iso })
                        .to_string(),
                )
            }

            // T18: web_search (only reachable when session has NOT read chat content!)
            "web_search" => {
                self.policy.lock().await.mark_tainted(false);
                let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
                Ok(json!({
                    "query": q,
                    "results": [],
                    "note": "Pencarian web hanya diizinkan pada sesi bersih tanpa akses isi chat."
                })
                .to_string())
            }

            // Write tools when untainted + Auto + allowlisted
            "organize_chat" | "mark_read" | "react_message" | "send_message" | "send_file"
            | "schedule_message" => {
                let chat_id = args
                    .get("chat_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let (rec_name, rec_num) = self.resolve_recipient_display(&chat_id).await;
                let req = {
                    let pol = self.policy.lock().await;
                    pol.build_approval_request(
                        Uuid::new_v4().to_string(),
                        tool_name,
                        rec_name,
                        rec_num,
                        chat_id,
                        args.get("body").and_then(|v| v.as_str()).unwrap_or(""),
                        None,
                        args.clone(),
                    )
                };
                self.execute_write_after_approval(tool_name, args, &req)
                    .await
            }

            other => Err(format!("Alat '{other}' tidak dikenal.")),
        }
    }

    async fn execute_write_after_approval(
        &self,
        tool_name: &str,
        args: &Value,
        req: &ApprovalRequest,
    ) -> Result<String, String> {
        let now_unix = Utc::now().timestamp();
        match tool_name {
            "organize_chat" => {
                let cid = args.get("chat_id").and_then(|v| v.as_str()).unwrap_or("");
                let act = args.get("action").and_then(|v| v.as_str()).unwrap_or("");
                let val_bool = args.get("value").and_then(|v| v.as_bool()).unwrap_or(true);
                match act {
                    "archive" => self
                        .storage
                        .set_chat_archived(&self.account_id, cid, val_bool)
                        .await
                        .map_err(|e| e.to_string())?,
                    "pin" => self
                        .storage
                        .set_chat_pinned(&self.account_id, cid, val_bool)
                        .await
                        .map_err(|e| e.to_string())?,
                    "favorite" => self
                        .storage
                        .set_chat_favorite(&self.account_id, cid, val_bool)
                        .await
                        .map_err(|e| e.to_string())?,
                    "mute" => self
                        .storage
                        .set_chat_muted(
                            &self.account_id,
                            cid,
                            if val_bool { Some(-1) } else { None },
                        )
                        .await
                        .map_err(|e| e.to_string())?,
                    _ => return Err(format!("Aksi organize_chat tidak dikenal: {act}")),
                }
                Ok(json!({ "status": "ok", "action": act, "chat_id": cid }).to_string())
            }
            "mark_read" => {
                let cid = args.get("chat_id").and_then(|v| v.as_str()).unwrap_or("");
                self.storage
                    .mark_chat_read(&self.account_id, cid)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(json!({ "status": "marked_read", "chat_id": cid }).to_string())
            }
            "schedule_message" => {
                let cid = args.get("chat_id").and_then(|v| v.as_str()).unwrap_or("");
                let body = args.get("body").and_then(|v| v.as_str()).unwrap_or("");
                let send_at = args
                    .get("send_at_unix")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(now_unix + 300);
                let rec = ScheduledMessageRecord {
                    id: Uuid::new_v4().to_string(),
                    account_id: self.account_id.clone(),
                    chat_id: cid.to_string(),
                    body: body.to_string(),
                    send_at,
                    status: "pending".to_string(),
                    created_at: now_unix,
                };
                self.storage
                    .create_scheduled_message(&rec)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(json!({
                    "status": "scheduled",
                    "id": rec.id,
                    "note": "Pesan akan terkirim hanya bila WahaDesk sedang berjalan."
                })
                .to_string())
            }
            "send_message" | "send_file" | "react_message" => {
                self.approved_outbound_queue.lock().await.push(req.clone());
                Ok(json!({
                    "status": "queued_for_transport",
                    "tool": tool_name,
                    "chat_id": req.chat_id
                })
                .to_string())
            }
            _ => Err(format!("Alat tulis '{tool_name}' tidak didukung.")),
        }
    }

    fn filter_and_format_messages(
        &self,
        msgs: Vec<Message>,
        chats: &[Chat],
        scope: &crate::policy::AssistantScope,
        chat_filter: Option<&str>,
        now_unix: i64,
        redact_on: bool,
    ) -> Vec<Value> {
        msgs.into_iter()
            .filter(|m| {
                if let Some(cf) = chat_filter {
                    if m.chat_id != cf {
                        return false;
                    }
                }
                let is_locked = chats
                    .iter()
                    .find(|c| c.chat_id == m.chat_id)
                    .map(|c| c.is_locked)
                    .unwrap_or(false);
                scope.can_read_chat(
                    &m.chat_id,
                    is_locked,
                    self.advanced_privacy_chats.contains(&m.chat_id),
                ) && scope.can_read_message(m.is_view_once, m.expires_at, now_unix)
            })
            .map(|m| {
                let body = if redact_on {
                    redact_sensitive_for_llm(&m.body)
                } else {
                    m.body
                };
                let sender = m.sender_name.map(|s| {
                    if redact_on {
                        redact_sensitive_for_llm(&s)
                    } else {
                        s
                    }
                });
                json!({
                    "citation": format!("[msg:{}:{}]", m.chat_id, m.message_id),
                    "chat_id": m.chat_id,
                    "message_id": m.message_id,
                    "sender": sender,
                    "body": body,
                    "timestamp": m.timestamp,
                })
            })
            .collect()
    }

    async fn resolve_recipient_display(&self, chat_id: &str) -> (String, String) {
        let chats = self
            .storage
            .list_chats(&self.account_id, 500, 0)
            .await
            .unwrap_or_default();
        let name = chats
            .into_iter()
            .find(|c| c.chat_id == chat_id)
            .map(|c| c.name)
            .unwrap_or_else(|| chat_id.to_string());
        let num = chat_id.split('@').next().unwrap_or(chat_id).to_string();
        (name, num)
    }

    async fn record_audit(&self, tool_name: &str, args: &Value, decision: &str, outcome: &str) {
        let args_summary: String = redact_sensitive_for_llm(&args.to_string())
            .chars()
            .take(240)
            .collect();
        let _ = self
            .storage
            .append_ai_audit(&AiAuditRecord {
                id: Uuid::new_v4().to_string(),
                account_id: self.account_id.clone(),
                session_id: Some(self.session_id.clone()),
                tool_name: tool_name.to_string(),
                args_summary,
                decision: decision.to_string(),
                outcome: outcome.chars().take(200).collect(),
                provider_name: self.provider_name.clone(),
                created_at: Utc::now().timestamp(),
            })
            .await;
    }
}
