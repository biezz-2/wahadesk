use serde::{Deserialize, Serialize};
use serde_json::Value;
use wahadesk_core::{Chat, ChatPresence, Message, MessageDirection, PresenceKind, SessionInfo};

#[derive(Debug, Clone, Deserialize)]
pub struct SessionSummaryDto {
    pub name: String,
    pub status: String,
    #[serde(default)]
    pub engine: Option<Value>,
    #[serde(default)]
    pub me: Option<SessionMeDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SessionMeDto {
    pub id: Option<String>,
    #[serde(rename = "pushName")]
    pub push_name: Option<String>,
}

impl SessionSummaryDto {
    pub fn extract_engine_name(&self) -> Option<String> {
        match self.engine.as_ref()? {
            Value::String(s) => Some(s.clone()),
            Value::Object(map) => map
                .get("engine")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            _ => None,
        }
    }

    pub fn into_domain(self) -> SessionInfo {
        let engine_name = self.extract_engine_name();
        let (me_id, me_push_name) = match self.me {
            Some(m) => (m.id, m.push_name),
            None => (None, None),
        };
        SessionInfo {
            name: self.name,
            status: self.status,
            engine_name,
            me_id,
            me_push_name,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChatOverviewDto {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(rename = "unreadCount", default)]
    pub unread_count: Option<i64>,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub pinned: bool,
    #[serde(rename = "isChannel", default)]
    pub is_channel: bool,
    #[serde(rename = "lastMessage", default)]
    pub last_message: Option<LastMessageDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LastMessageDto {
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub timestamp: Option<i64>,
    /// WAHA lastMessage adalah pesan penuh: fromMe/ack nyata untuk
    /// centang preview. Embedded lama mungkin tidak mengirimnya
    /// (tetap None -> tanpa centang, bukan tebakan prefiks teks).
    #[serde(rename = "fromMe", default)]
    pub from_me: Option<bool>,
    #[serde(default)]
    pub ack: Option<i64>,
}

impl ChatOverviewDto {
    pub fn into_domain(self, account_id: &str) -> Chat {
        let display = self
            .name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| self.id.clone());
        let (last_ts, last_preview, last_from_me, last_ack) = match self.last_message {
            Some(lm) => (lm.timestamp, lm.body, lm.from_me, lm.ack),
            None => (None, None, None, None),
        };
        let is_channel = self.is_channel || self.id.ends_with("@newsletter");
        Chat {
            account_id: account_id.to_string(),
            chat_id: self.id,
            name: display,
            unread_count: self.unread_count.unwrap_or(0),
            last_message_ts: last_ts,
            last_message_preview: last_preview,
            picture_ref: None,
            is_archived: self.archived,
            is_pinned: self.pinned,
            is_channel,
            last_message_from_me: last_from_me,
            last_message_ack: last_ack,
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct MessageDto {
    pub id: String,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(rename = "fromMe", default)]
    pub from_me: bool,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub timestamp: Option<i64>,
    #[serde(default)]
    pub ack: Option<i64>,
    #[serde(rename = "type", default)]
    pub msg_type: Option<String>,
    #[serde(rename = "mediaRef", default)]
    pub media_ref: Option<String>,
    #[serde(rename = "senderJid", default)]
    pub sender_jid: Option<String>,
    #[serde(rename = "senderName", default)]
    pub sender_name: Option<String>,
    #[serde(rename = "senderPhone", default)]
    pub sender_phone: Option<String>,
    #[serde(rename = "quotedId", default)]
    pub quoted_id: Option<String>,
    #[serde(rename = "quotedSender", default)]
    pub quoted_sender: Option<String>,
    #[serde(rename = "quotedBody", default)]
    pub quoted_body: Option<String>,
    #[serde(default)]
    pub reaction: Option<String>,
    #[serde(rename = "fileName", default)]
    pub file_name: Option<String>,
    #[serde(rename = "fileSize", default)]
    pub file_size: Option<i64>,
    #[serde(rename = "mimeType", default)]
    pub mime_type: Option<String>,
    #[serde(rename = "durationS", default)]
    pub duration_s: Option<i64>,
    #[serde(rename = "isViewOnce", default)]
    pub is_view_once: bool,
    #[serde(rename = "expiresAt", default)]
    pub expires_at: Option<i64>,
}

impl MessageDto {
    pub fn into_domain(self, account_id: &str, fallback_chat_id: &str) -> Message {
        let chat_id = if self.from_me {
            self.to.unwrap_or_else(|| fallback_chat_id.to_string())
        } else {
            self.from.unwrap_or_else(|| fallback_chat_id.to_string())
        };
        Message {
            account_id: account_id.to_string(),
            message_id: self.id,
            chat_id,
            direction: if self.from_me {
                MessageDirection::Outbound
            } else {
                MessageDirection::Inbound
            },
            msg_type: self.msg_type.unwrap_or_else(|| "text".to_string()),
            body: self.body.unwrap_or_default(),
            media_ref: self.media_ref.filter(|s| !s.is_empty()),
            ack: self.ack.unwrap_or(0),
            timestamp: self.timestamp.unwrap_or(0),
            is_edited: false,
            is_revoked: false,
            sender_jid: self.sender_jid.filter(|s| !s.is_empty()),
            sender_name: self.sender_name.filter(|s| !s.is_empty()),
            sender_phone: self.sender_phone.filter(|s| !s.is_empty()),
            quoted_id: self.quoted_id.filter(|s| !s.is_empty()),
            quoted_sender: self.quoted_sender.filter(|s| !s.is_empty()),
            quoted_body: self.quoted_body.filter(|s| !s.is_empty()),
            reaction: self.reaction.filter(|s| !s.is_empty()),
            is_starred: false,
            file_name: self.file_name.filter(|s| !s.is_empty()),
            file_size: self.file_size,
            mime_type: self.mime_type.filter(|s| !s.is_empty()),
            duration_s: self.duration_s,
            is_view_once: self.is_view_once,
            expires_at: self.expires_at.filter(|ts| *ts > 0),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct StickerDto {
    pub sha256: String,
    #[serde(rename = "localPath", default)]
    pub local_path: String,
    #[serde(default)]
    pub mimetype: String,
    #[serde(rename = "isFavorite", default)]
    pub is_favorite: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SendTextRequest<'a> {
    pub session: &'a str,
    #[serde(rename = "chatId")]
    pub chat_id: &'a str,
    pub text: &'a str,
    #[serde(rename = "replyToId", skip_serializing_if = "Option::is_none")]
    pub reply_to_id: Option<&'a str>,
    #[serde(rename = "replyToSender", skip_serializing_if = "Option::is_none")]
    pub reply_to_sender: Option<&'a str>,
    #[serde(rename = "replyToBody", skip_serializing_if = "Option::is_none")]
    pub reply_to_body: Option<&'a str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SendMediaRequest<'a> {
    pub session: &'a str,
    #[serde(rename = "chatId")]
    pub chat_id: &'a str,
    pub kind: &'a str,
    pub filename: &'a str,
    pub mimetype: &'a str,
    #[serde(rename = "dataBase64")]
    pub data_base64: String,
    pub caption: &'a str,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SendTextResponse {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(rename = "mediaRef", default)]
    pub media_ref: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct QrResponseDto {
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub data: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WsEnvelopeDto {
    #[serde(default)]
    pub id: Option<String>,
    pub event: String,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub payload: Value,
}

impl WsEnvelopeDto {
    pub fn dedupe_event_id(&self) -> String {
        if let Some(ref id) = self.id {
            return id.clone();
        }
        let msg_id = self
            .payload
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        format!("{}:{msg_id}", self.event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_waha_session_with_engine_object_and_unknown_fields() {
        let json = r#"{
            "name": "default",
            "status": "WORKING",
            "engine": {"engine": "NOWEB", "state": "CONNECTED"},
            "me": {"id": "6281234567890@c.us", "pushName": "Biezz"},
            "futureUnknownField": {"nested": true}
        }"#;
        let dto: SessionSummaryDto = serde_json::from_str(json).expect("harus terurai (A2)");
        let info = dto.into_domain();
        assert_eq!(info.name, "default");
        assert_eq!(info.status, "WORKING");
        assert_eq!(info.engine_name.as_deref(), Some("NOWEB"));
        assert_eq!(info.me_id.as_deref(), Some("6281234567890@c.us"));
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusDto {
    pub id: String,
    #[serde(default)]
    pub sender_jid: String,
    #[serde(default)]
    pub sender_name: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub msg_type: String,
    #[serde(default)]
    pub media_path: String,
    #[serde(default)]
    pub timestamp: i64,
}

fn ts_secs(v: Option<&Value>) -> Option<i64> {
    let v = v?;
    if let Some(i) = v.as_i64() {
        // Milidetik (> tahun 2100 dalam detik) dinormalkan ke detik.
        return Some(if i > 4_102_444_800 { i / 1000 } else { i });
    }
    v.as_f64().map(|f| {
        if f > 4_102_444_800.0 {
            (f / 1000.0) as i64
        } else {
            f as i64
        }
    })
}

/// Urai payload `presence.update` WAHA resmi:
/// `{id: chatId, presences: [{participant, lastKnownPresence, lastSeen}]}`
/// (docs waha.devlike.pro/docs/how-to/presence/) dan varian embedded
/// datar `{chatId, participant, presence|status, lastSeen}`.
/// Entri tanpa status dikenal dibuang, tidak ditebak.
pub fn parse_presence_payload(payload: &Value, now_ts: i64) -> Vec<ChatPresence> {
    let chat_id = payload
        .get("id")
        .or_else(|| payload.get("chatId"))
        .or_else(|| payload.get("chat_id"))
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let mut out = Vec::new();
    let mut push = |participant: &str, kind_s: Option<&str>, last_seen: Option<&Value>| {
        if let Some(kind) = kind_s.and_then(PresenceKind::from_waha_str) {
            out.push(ChatPresence {
                chat_id: chat_id.clone(),
                participant: if participant.is_empty() {
                    chat_id.clone()
                } else {
                    participant.to_string()
                },
                kind,
                last_seen_ts: ts_secs(last_seen).filter(|t| *t > 0),
                updated_at_ts: now_ts,
            });
        }
    };
    if let Some(list) = payload.get("presences").and_then(|v| v.as_array()) {
        for item in list {
            push(
                item.get("participant")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default(),
                item.get("lastKnownPresence")
                    .or_else(|| item.get("presence"))
                    .or_else(|| item.get("status"))
                    .and_then(|v| v.as_str()),
                item.get("lastSeen").or_else(|| item.get("last_seen")),
            );
        }
    } else {
        push(
            payload
                .get("participant")
                .and_then(|v| v.as_str())
                .unwrap_or_default(),
            payload
                .get("lastKnownPresence")
                .or_else(|| payload.get("presence"))
                .or_else(|| payload.get("status"))
                .and_then(|v| v.as_str()),
            payload.get("lastSeen").or_else(|| payload.get("last_seen")),
        );
    }
    out
}

/// Respons GET /api/{session}/presence/{chatId}: objek presence tunggal,
/// `{presences:[...]}`, atau array. Dinormalkan lewat parser yang sama.
pub fn parse_presence_response(chat_id: &str, body: &Value, now_ts: i64) -> Vec<ChatPresence> {
    if let Some(arr) = body.as_array() {
        let mut out = Vec::new();
        for item in arr {
            let mut v = item.clone();
            if let Some(obj) = v.as_object_mut() {
                obj.entry("id".to_string())
                    .or_insert_with(|| Value::String(chat_id.to_string()));
            }
            out.extend(parse_presence_payload(&v, now_ts));
        }
        return out;
    }
    let mut v = body.clone();
    if let Some(obj) = v.as_object_mut() {
        obj.entry("id".to_string())
            .or_insert_with(|| Value::String(chat_id.to_string()));
    }
    parse_presence_payload(&v, now_ts)
}

/// Urai event `message.reaction` WAHA resmi:
/// `{from, to, reaction: {text, messageId}}` (docs how-to/receive-messages)
/// dan varian embedded `{chatId, messageId, emoji|reaction}`.
/// Kembalikan (chat_id, message_id_sasaran, emoji; kosong = reaksi dicabut).
pub fn parse_reaction_payload(payload: &Value) -> Option<(String, String, Option<String>)> {
    let reaction = payload.get("reaction");
    let message_id = reaction
        .and_then(|r| r.get("messageId").or_else(|| r.get("message_id")))
        .or_else(|| payload.get("messageId"))
        .or_else(|| payload.get("message_id"))
        .and_then(|v| v.as_str())?
        .to_string();
    let emoji = reaction
        .and_then(|r| {
            r.get("text")
                .or_else(|| r.get("emoji"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .or_else(|| r.as_str().map(|s| s.to_string()))
        })
        .or_else(|| {
            payload
                .get("emoji")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        })
        .filter(|s| !s.is_empty());
    let from_me = payload
        .get("fromMe")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let chat_id = payload
        .get("chatId")
        .or_else(|| payload.get("chat_id"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or_else(|| {
            if from_me {
                payload
                    .get("to")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
            } else {
                payload
                    .get("from")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
            }
        })
        .unwrap_or_default();
    Some((chat_id, message_id, emoji))
}

#[cfg(test)]
mod presence_reaction_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_waha_presence_update_group_and_direct() {
        let payload = json!({"id":"120@g.us","presences":[
            {"participant":"6281@lid","lastKnownPresence":"typing","lastSeen":null},
            {"participant":"6282@lid","lastKnownPresence":"offline","lastSeen":1700000000},
            {"participant":"6283@lid","lastKnownPresence":"aneh","lastSeen":null}
        ]});
        let out = parse_presence_payload(&payload, 1_700_000_100);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].kind, PresenceKind::Typing);
        assert_eq!(out[1].last_seen_ts, Some(1_700_000_000));
        let flat = json!({"chatId":"628@c.us","presence":"online"});
        let out = parse_presence_payload(&flat, 5);
        assert_eq!(out[0].participant, "628@c.us");
        assert_eq!(out[0].kind, PresenceKind::Online);
    }

    #[test]
    fn parses_waha_reaction_event_and_removal() {
        let payload = json!({"from":"628@c.us","fromMe":false,
            "reaction":{"text":"\u{1f44d}","messageId":"true_628@c.us_AAA"}});
        let (chat, mid, emoji) = parse_reaction_payload(&payload).unwrap();
        assert_eq!(chat, "628@c.us");
        assert_eq!(mid, "true_628@c.us_AAA");
        assert!(emoji.is_some());
        let removed = json!({"chatId":"628@c.us","messageId":"m1","emoji":""});
        assert_eq!(parse_reaction_payload(&removed).unwrap().2, None);
    }

    #[test]
    fn last_message_dto_carries_from_me_and_ack() {
        let dto: ChatOverviewDto = serde_json::from_str(
            r#"{"id":"628@c.us","lastMessage":{"body":"halo","timestamp":10,"fromMe":true,"ack":3}}"#,
        )
        .unwrap();
        let chat = dto.into_domain("acc");
        assert_eq!(chat.last_tick_ack(), Some(3));
        let dto: ChatOverviewDto = serde_json::from_str(
            r#"{"id":"628@c.us","lastMessage":{"body":"halo","timestamp":10}}"#,
        )
        .unwrap();
        assert_eq!(dto.into_domain("acc").last_tick_ack(), None);
    }
}
