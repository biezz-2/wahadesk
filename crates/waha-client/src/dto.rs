use serde::{Deserialize, Serialize};
use serde_json::Value;
use wahadesk_core::{Chat, Message, MessageDirection, SessionInfo};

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
    #[serde(rename = "communityJid", default)]
    pub community_jid: Option<String>,
    #[serde(rename = "communityName", default)]
    pub community_name: Option<String>,
    #[serde(rename = "isAnnouncement", default)]
    pub is_announcement: bool,
    #[serde(rename = "lastMessage", default)]
    pub last_message: Option<LastMessageDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LastMessageDto {
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub timestamp: Option<i64>,
}

impl ChatOverviewDto {
    pub fn into_domain(self, account_id: &str) -> Chat {
        let display = self
            .name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| self.id.clone());
        let (last_ts, last_preview) = match self.last_message {
            Some(lm) => (lm.timestamp, lm.body),
            None => (None, None),
        };
        let is_channel = self.is_channel || self.id.ends_with("@newsletter");
        let community_jid = self
            .community_jid
            .filter(|j| !j.trim().is_empty() && *j != self.id);
        let community_name = self.community_name.filter(|n| !n.trim().is_empty());
        let is_announcement = self.is_announcement;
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
            community_jid,
            community_name,
            is_announcement,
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

#[cfg(test)]
mod community_relation_tests {
    use super::*;
    use wahadesk_core::CommunitySummary;

    #[test]
    fn overview_carries_community_relation() {
        let dto: ChatOverviewDto = serde_json::from_value(serde_json::json!({
            "id": "120363000000000103@g.us",
            "name": "Subgrup Satu",
            "unreadCount": 0,
            "communityJid": "120363000000000101@g.us",
            "communityName": "Komunitas A",
            "isAnnouncement": true
        }))
        .unwrap();
        let chat = dto.into_domain("acc-1");
        assert_eq!(
            chat.community_jid.as_deref(),
            Some("120363000000000101@g.us")
        );
        assert_eq!(chat.community_name.as_deref(), Some("Komunitas A"));
        assert!(chat.is_announcement);
        assert!(!chat.is_channel);
    }

    #[test]
    fn overview_without_community_fields_still_parses() {
        let dto: ChatOverviewDto = serde_json::from_value(serde_json::json!({
            "id": "120363000000000103@g.us",
            "name": "Subgrup Satu"
        }))
        .unwrap();
        let chat = dto.into_domain("acc-1");
        assert!(chat.community_jid.is_none());
        assert!(!chat.is_announcement);
    }

    #[test]
    fn community_summary_old_shape_defaults_new_fields() {
        let comm: CommunitySummary = serde_json::from_value(serde_json::json!({
            "jid": "120363000000000101@g.us",
            "name": "Komunitas A",
            "description": "",
            "announcement_jid": null,
            "joined_subgroups": ["120363000000000103@g.us"],
            "joinable_subgroups": []
        }))
        .unwrap();
        assert!(comm.joined_subgroup_details.is_empty());
        assert!(comm.error.is_none());
        assert!(!comm.announcement_joined);
    }

    #[test]
    fn community_summary_new_shape_carries_names_and_error() {
        let comm: CommunitySummary = serde_json::from_value(serde_json::json!({
            "jid": "120363000000000101@g.us",
            "name": "Komunitas A",
            "description": "",
            "announcement_jid": "120363000000000102@g.us",
            "announcement_name": "Pengumuman A",
            "announcement_joined": true,
            "joined_subgroups": ["120363000000000103@g.us"],
            "joined_subgroup_details": [{
                "chat_id": "120363000000000103@g.us",
                "name": "Subgrup Satu",
                "description": "",
                "community_jid": "120363000000000101@g.us",
                "community_name": "Komunitas A",
                "participant_count": 12,
                "members": [],
                "is_announcement": false,
                "can_add_group": false
            }],
            "joinable_subgroups": [],
            "error": "Sebagian grup komunitas ini gagal dimuat: timeout"
        }))
        .unwrap();
        assert_eq!(comm.announcement_name.as_deref(), Some("Pengumuman A"));
        assert_eq!(comm.joined_subgroup_details[0].name, "Subgrup Satu");
        assert!(comm.error.is_some());
    }
}
