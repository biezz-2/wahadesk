use serde::{Deserialize, Serialize};
use serde_json::Value;
use wahadesk_core::{
    display_label_for_jid, format_phone_from_jid, is_lid_jid, is_phone_jid, is_placeholder_name,
    jid_user, Chat, ChatPresence, GroupMember, GroupMetadata, Message, MessageDirection,
    PresenceKind, SessionInfo,
};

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
    /// `None` bila backend tidak mengirim field ini (WAHA remote lama);
    /// engine tertanam selalu mengirimnya sehingga leave-channel
    /// (`Some(false)`) tidak dihidupkan lagi oleh suffix @newsletter.
    #[serde(rename = "isChannel", default)]
    pub is_channel: Option<bool>,
    #[serde(rename = "communityJid", default)]
    pub community_jid: Option<String>,
    #[serde(rename = "communityName", default)]
    pub community_name: Option<String>,
    #[serde(rename = "isAnnouncement", default)]
    pub is_announcement: bool,
    /// muted_until detik Unix dari engine: 0 = tidak bisu,
    /// -1 = selamanya, >0 = bisu sampai timestamp itu (issue 3).
    #[serde(rename = "mutedUntil", default)]
    pub muted_until: i64,
    #[serde(rename = "lastMessage", default)]
    pub last_message: Option<LastMessageDto>,
    /// Additive identity fields from embedded engine (issue 1).
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub lid: Option<String>,
    #[serde(rename = "pnJid", default)]
    pub pn_jid: Option<String>,
    /// WAHA resmi: URL foto chat. Tidak disimpan sebagai picture_ref
    /// (domain hanya menerima path lokal, FR-012); avatar dimuat lewat
    /// endpoint picture resmi.
    #[serde(default)]
    pub picture: Option<String>,
    /// WAHA resmi: struktur chat mentah per engine. unread/archived/
    /// pinned/mute hanya ada di sini (bentuknya beda per engine),
    /// bukan top-level seperti engine tertanam.
    #[serde(rename = "_chat", default)]
    pub raw_chat: Option<Value>,
}

/// Baca bool dari `_chat` WAHA resmi dengan beberapa nama field yang
/// dipakai engine berbeda (WEBJS/NOWEB/GOWS). None = tidak dilaporkan.
fn raw_chat_bool(raw: &Option<Value>, keys: &[&str]) -> Option<bool> {
    let obj = raw.as_ref()?.as_object()?;
    keys.iter()
        .find_map(|k| obj.get(*k).and_then(|v| v.as_bool()))
}

fn raw_chat_i64(raw: &Option<Value>, keys: &[&str]) -> Option<i64> {
    let obj = raw.as_ref()?.as_object()?;
    keys.iter().find_map(|k| {
        obj.get(*k).and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
    })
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
        // Canonicalize LID chats to PN when mapping resolved; keep LID
        // for storage merging of legacy rows.
        let (chat_id, lid) = if is_lid_jid(&self.id) {
            match self.pn_jid.as_deref().filter(|pn| is_phone_jid(pn)) {
                Some(pn) => (pn.to_string(), Some(self.id.clone())),
                None => (self.id.clone(), self.lid.clone()),
            }
        } else {
            (self.id.clone(), self.lid.clone())
        };
        let phone = self
            .phone
            .filter(|p| !p.trim().is_empty())
            .filter(|p| {
                !(is_lid_jid(&chat_id)
                    && p.chars().filter(|c| c.is_ascii_digit()).collect::<String>()
                        == jid_user(&chat_id))
            })
            .or_else(|| format_phone_from_jid(&chat_id));
        let display = self
            .name
            .filter(|n| !is_placeholder_name(n, &chat_id))
            .unwrap_or_else(|| {
                phone
                    .clone()
                    .unwrap_or_else(|| display_label_for_jid(&chat_id))
            });
        let (last_ts, last_preview, last_from_me, last_ack) = match self.last_message {
            Some(lm) => (lm.timestamp, lm.body, lm.from_me, lm.ack),
            None => (None, None, None, None),
        };
        let is_channel = self
            .is_channel
            .unwrap_or_else(|| chat_id.ends_with("@newsletter"));
        let community_jid = self
            .community_jid
            .filter(|j| !j.trim().is_empty() && *j != chat_id);
        let community_name = self.community_name.filter(|n| !n.trim().is_empty());
        let is_announcement = self.is_announcement;
        // WAHA resmi: bendera chat ada di `_chat`, bukan top-level.
        // Top-level engine tertanam menang bila terisi; `_chat` mengisi
        // yang absen. Tidak dilaporkan = false/0, bukan tebakan.
        let raw_unread = raw_chat_i64(&self.raw_chat, &["unreadCount", "unread_count"]);
        let raw_archived = raw_chat_bool(&self.raw_chat, &["archived", "isArchived"]);
        let raw_pinned = raw_chat_bool(&self.raw_chat, &["pinned", "isPinned"]);
        let raw_muted_until = raw_chat_i64(
            &self.raw_chat,
            &["mutedUntil", "muteExpiration", "muted_until"],
        )
        .map(|v| if v > 4_102_444_800 { v / 1000 } else { v })
        .filter(|v| *v != 0)
        .or_else(|| {
            raw_chat_bool(&self.raw_chat, &["isMuted", "muted"])
                .filter(|m| *m)
                .map(|_| -1)
        });
        let muted_until = match self.muted_until {
            0 => raw_muted_until,
            v => Some(v),
        };
        let unread_count = self.unread_count.or(raw_unread).unwrap_or(0);
        let is_archived = self.archived || raw_archived.unwrap_or(false);
        let is_pinned = self.pinned || raw_pinned.unwrap_or(false);
        Chat {
            account_id: account_id.to_string(),
            chat_id,
            name: display,
            phone,
            lid,
            unread_count,
            last_message_ts: last_ts,
            last_message_preview: last_preview,
            picture_ref: None,
            is_archived,
            is_pinned,
            is_channel,
            community_jid,
            community_name,
            is_announcement,
            muted_until,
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
    /// WAHA resmi: pengirim sebenarnya di grup (from = grup).
    #[serde(default)]
    pub participant: Option<String>,
    /// WAHA resmi: nama push pengirim (sebagian engine).
    #[serde(rename = "pushName", default)]
    pub push_name: Option<String>,
    #[serde(rename = "hasMedia", default)]
    pub has_media: bool,
    /// WAHA resmi: media terunduh server {url, mimetype, filename}.
    #[serde(default)]
    pub media: Option<MessageMediaDto>,
    /// WAHA resmi: kutipan balas {id, participant, body}.
    #[serde(rename = "replyTo", default)]
    pub reply_to: Option<ReplyToDto>,
    /// Data mentah engine (notifyName/pushName/type); hanya dibaca
    /// defensif, tidak pernah ditampilkan mentah.
    #[serde(rename = "_data", default)]
    pub raw_data: Option<Value>,
    #[serde(rename = "isEdited", default)]
    pub is_edited: bool,
    #[serde(rename = "isRevoked", default)]
    pub is_revoked: bool,
    #[serde(rename = "isForwarded", default)]
    pub is_forwarded: bool,
    #[serde(rename = "forwardingScore", default)]
    pub forwarding_score: i64,
    #[serde(rename = "pinnedUntil", default)]
    pub pinned_until: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MessageMediaDto {
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub mimetype: Option<String>,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub error: Option<Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReplyToDto {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub participant: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
}

/// Petakan tipe pesan WAHA resmi (WEBJS: chat/ptt/...) dan mimetype
/// media ke msg_type domain. Tanpa bukti media, tetap teks.
fn official_msg_type(raw_type: Option<&str>, mime: Option<&str>, has_media: bool) -> String {
    match raw_type.map(|t| t.trim().to_ascii_lowercase()).as_deref() {
        Some("image") => return "image".into(),
        Some("video") => return "video".into(),
        Some("ptt") | Some("voice") => return "voice".into(),
        Some("audio") => return "audio".into(),
        Some("sticker") => return "sticker".into(),
        Some("document") => return "document".into(),
        Some("location") => return "location".into(),
        Some("vcard") | Some("contact") | Some("multi_vcard") => return "contact".into(),
        Some("gif") => return "gif".into(),
        _ => {}
    }
    if let Some(mime) = mime {
        let mime = mime.to_ascii_lowercase();
        if mime.starts_with("image/webp") {
            return "sticker".into();
        }
        if mime.starts_with("image/") {
            return "image".into();
        }
        if mime.starts_with("video/") {
            return "video".into();
        }
        if mime.starts_with("audio/") {
            return "audio".into();
        }
        if has_media {
            return "document".into();
        }
    } else if has_media {
        return "document".into();
    }
    "text".into()
}

impl MessageDto {
    pub fn into_domain(self, account_id: &str, fallback_chat_id: &str) -> Message {
        let chat_id = if self.from_me {
            self.to.unwrap_or_else(|| fallback_chat_id.to_string())
        } else {
            self.from.unwrap_or_else(|| fallback_chat_id.to_string())
        };
        // WAHA resmi: participant = pengirim grup; senderJid kustom
        // engine tertanam menang bila ada.
        let sender_jid = self
            .sender_jid
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| self.participant.clone().filter(|s| !s.is_empty()));
        let raw_notify_name = self
            .push_name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.raw_data.as_ref().and_then(|d| {
                    d.get("notifyName")
                        .or_else(|| d.get("pushName"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                })
            });
        let raw_type = self.msg_type.clone().or_else(|| {
            self.raw_data
                .as_ref()
                .and_then(|d| d.get("type"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        });
        let media_mime = self
            .mime_type
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.media
                    .as_ref()
                    .and_then(|m| m.mimetype.clone())
                    .filter(|s| !s.is_empty())
            });
        let media_file_name = self
            .file_name
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.media
                    .as_ref()
                    .and_then(|m| m.filename.clone())
                    .filter(|s| !s.is_empty())
            });
        let media_ref = self
            .media_ref
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.media
                    .as_ref()
                    .and_then(|m| m.url.clone())
                    .filter(|s| !s.is_empty())
            });
        let quoted_id = self
            .quoted_id
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.reply_to
                    .as_ref()
                    .and_then(|r| r.id.clone())
                    .filter(|s| !s.is_empty())
            });
        let quoted_sender_raw = self
            .quoted_sender
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.reply_to
                    .as_ref()
                    .and_then(|r| r.participant.clone())
                    .filter(|s| !s.trim().is_empty())
            });
        let quoted_body = self
            .quoted_body
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.reply_to
                    .as_ref()
                    .and_then(|r| r.body.clone())
                    .filter(|s| !s.is_empty())
            });
        let sender_name_raw = self
            .sender_name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or(raw_notify_name);
        Message {
            account_id: account_id.to_string(),
            message_id: self.id,
            chat_id,
            direction: if self.from_me {
                MessageDirection::Outbound
            } else {
                MessageDirection::Inbound
            },
            msg_type: official_msg_type(
                raw_type.as_deref(),
                media_mime.as_deref(),
                self.has_media || self.media.is_some(),
            ),
            body: self.body.unwrap_or_default(),
            media_ref,
            ack: self.ack.unwrap_or(0),
            timestamp: self.timestamp.unwrap_or(0),
            is_edited: self.is_edited,
            is_revoked: self.is_revoked,
            sender_jid: sender_jid.clone(),
            sender_name: sender_name_raw.map(|s| {
                let sender = sender_jid.as_deref().unwrap_or("");
                if is_placeholder_name(&s, sender) {
                    format_phone_from_jid(sender).unwrap_or_else(|| display_label_for_jid(sender))
                } else {
                    s
                }
            }),
            sender_phone: self
                .sender_phone
                .filter(|s| !s.trim().is_empty())
                .filter(|s| match sender_jid.as_deref() {
                    Some(jid) if is_lid_jid(jid) => {
                        s.chars().filter(|c| c.is_ascii_digit()).collect::<String>()
                            != jid_user(jid)
                    }
                    _ => true,
                }),
            quoted_id,
            quoted_sender: quoted_sender_raw.map(|s| {
                if is_lid_jid(&s) {
                    display_label_for_jid(&s)
                } else if let Some(phone) = format_phone_from_jid(&s) {
                    phone
                } else {
                    s
                }
            }),
            quoted_body,
            reaction: self.reaction.filter(|s| !s.is_empty()),
            is_starred: false,
            file_name: media_file_name,
            file_size: self.file_size,
            mime_type: media_mime,
            duration_s: self.duration_s,
            is_view_once: self.is_view_once,
            expires_at: self.expires_at.filter(|ts| *ts > 0),
            is_forwarded: self.is_forwarded || self.forwarding_score > 0,
            forwarding_score: self.forwarding_score.max(0),
            pinned_until: self.pinned_until.filter(|ts| *ts > 0),
        }
    }
}

/// One sticker in the synced library (issue 5). `state` is
/// "ready" | "pending" | "failed"; failed/pending stickers stay visible
/// with an honest error instead of silently disappearing.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct StickerDto {
    pub sha256: String,
    #[serde(rename = "localPath", default)]
    pub local_path: String,
    #[serde(default)]
    pub mimetype: String,
    #[serde(rename = "isFavorite", default)]
    pub is_favorite: bool,
    #[serde(rename = "isRecent", default)]
    pub is_recent: bool,
    #[serde(rename = "lastSentTs", default)]
    pub last_sent_ts: i64,
    #[serde(default)]
    pub source: String,
    #[serde(rename = "packIds", default)]
    pub pack_ids: Vec<String>,
    #[serde(rename = "isAnimated", default)]
    pub is_animated: bool,
    #[serde(rename = "isLottie", default)]
    pub is_lottie: bool,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default = "default_sticker_state")]
    pub state: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(rename = "updatedAt", default)]
    pub updated_at: i64,
}

fn default_sticker_state() -> String {
    "ready".to_string()
}

impl StickerDto {
    pub fn is_ready(&self) -> bool {
        self.state == "ready"
    }
}

/// A sticker pack known to this device. WhatsApp/whatsmeow has no API to
/// enumerate every pack installed on the phone, so this list only holds
/// packs revealed by a chat message or otherwise discovered.
#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
pub struct StickerPackDto {
    #[serde(rename = "packId", default)]
    pub pack_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(rename = "stickerCount", default)]
    pub sticker_count: usize,
    #[serde(rename = "readyCount", default)]
    pub ready_count: usize,
    #[serde(rename = "failedCount", default)]
    pub failed_count: usize,
    #[serde(rename = "stickerSha256s", default)]
    pub sticker_sha256s: Vec<String>,
    #[serde(rename = "updatedAt", default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
pub struct StickerCountsDto {
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub recent: usize,
    #[serde(default)]
    pub favorite: usize,
    #[serde(default)]
    pub packs: usize,
    #[serde(rename = "packItems", default)]
    pub pack_items: usize,
    #[serde(default)]
    pub failed: usize,
    #[serde(default)]
    pub pending: usize,
}

/// One page of the sticker library; pagination is explicit, no silent cap.
#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
pub struct StickerPageDto {
    #[serde(default)]
    pub items: Vec<StickerDto>,
    #[serde(default)]
    pub packs: Vec<StickerPackDto>,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub limit: usize,
    #[serde(default)]
    pub offset: usize,
    #[serde(rename = "hasMore", default)]
    pub has_more: bool,
    #[serde(default)]
    pub counts: StickerCountsDto,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
pub struct StickerRefreshDto {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub counts: StickerCountsDto,
}

/// Kutipan balas terstruktur (issue 4). `participant_jid` adalah identitas
/// protokol (JID PN/LID, bukan nama tampilan); `display_name` hanya untuk
/// tampilan kutipan di sisi pengirim. Engine membangun QuotedMessage sesuai
/// `quoted_type` (proto asli dari cache bila ada).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplyQuote<'a> {
    pub message_id: &'a str,
    pub participant_jid: Option<&'a str>,
    pub display_name: &'a str,
    pub quoted_type: &'a str,
    pub quoted_body: &'a str,
    pub quoted_caption: Option<&'a str>,
    pub file_name: Option<&'a str>,
    pub mime_type: Option<&'a str>,
    pub duration_s: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SendTextRequest<'a> {
    pub session: &'a str,
    #[serde(rename = "chatId")]
    pub chat_id: &'a str,
    pub text: &'a str,
    #[serde(rename = "replyToId", skip_serializing_if = "Option::is_none")]
    pub reply_to_id: Option<&'a str>,
    /// Participant JID kutipan (bukan nama tampilan).
    #[serde(rename = "replyToSender", skip_serializing_if = "Option::is_none")]
    pub reply_to_sender: Option<&'a str>,
    #[serde(rename = "replyToSenderName", skip_serializing_if = "Option::is_none")]
    pub reply_to_sender_name: Option<&'a str>,
    #[serde(rename = "replyToBody", skip_serializing_if = "Option::is_none")]
    pub reply_to_body: Option<&'a str>,
    #[serde(rename = "replyToType", skip_serializing_if = "Option::is_none")]
    pub reply_to_type: Option<&'a str>,
    #[serde(rename = "replyToCaption", skip_serializing_if = "Option::is_none")]
    pub reply_to_caption: Option<&'a str>,
    #[serde(rename = "replyToFileName", skip_serializing_if = "Option::is_none")]
    pub reply_to_file_name: Option<&'a str>,
    #[serde(rename = "replyToMimeType", skip_serializing_if = "Option::is_none")]
    pub reply_to_mime_type: Option<&'a str>,
    #[serde(rename = "replyToDurationS", skip_serializing_if = "Option::is_none")]
    pub reply_to_duration_s: Option<i64>,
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
    /// Voice note: durasi detik (AudioMessage.seconds di engine).
    #[serde(rename = "durationS", skip_serializing_if = "Option::is_none")]
    pub duration_s: Option<i64>,
    /// Voice note: waveform peaks 0..=100, base64
    /// (AudioMessage.waveform di engine).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waveform: Option<String>,
}

/// WAHA Remote resmi: `POST /api/sendVoice` — PTT melekat pada
/// endpoint; `convert=false` karena berkas sudah OGG/Opus.
#[derive(Debug, Clone, Serialize)]
pub struct SendVoiceRequest<'a> {
    pub session: &'a str,
    #[serde(rename = "chatId")]
    pub chat_id: &'a str,
    pub file: SendVoiceFile<'a>,
    pub convert: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SendVoiceFile<'a> {
    pub mimetype: &'a str,
    pub filename: &'a str,
    pub data: String,
}

/// Id pesan WAHA resmi adalah string `true_{chatId}_{id}`; sebagian
/// engine lama mengembalikan objek `{_serialized}`. Terima keduanya.
fn de_message_id<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::String(s)) if !s.is_empty() => Some(s),
        Some(Value::Object(map)) => map
            .get("_serialized")
            .or_else(|| map.get("id"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        _ => None,
    })
}

#[derive(Debug, Clone, Deserialize)]
pub struct SendTextResponse {
    #[serde(default, deserialize_with = "de_message_id")]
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

    #[test]
    fn lid_chat_canonicalizes_to_pn_with_saved_name() {
        let json = r#"{
            "id": "621234567890123@lid", "name": "Joko Contoh",
            "phone": "+62 812-3456-7890", "lid": "621234567890123@lid",
            "pnJid": "6281234567890@s.whatsapp.net", "unreadCount": 2
        }"#;
        let chat = serde_json::from_str::<ChatOverviewDto>(json)
            .unwrap()
            .into_domain("acc");
        assert_eq!(chat.chat_id, "6281234567890@s.whatsapp.net");
        assert_eq!(chat.lid.as_deref(), Some("621234567890123@lid"));
        assert_eq!(chat.name, "Joko Contoh");
        assert_eq!(chat.phone.as_deref(), Some("+62 812-3456-7890"));
    }

    #[test]
    fn unmapped_lid_never_shows_digits() {
        let json = r#"{
            "id": "621234567890123@lid", "name": "621234567890123",
            "phone": "+62 123-4567-890123"
        }"#;
        let chat = serde_json::from_str::<ChatOverviewDto>(json)
            .unwrap()
            .into_domain("acc");
        assert_eq!(chat.name, "Pengguna WhatsApp");
        assert_eq!(chat.phone, None);
    }

    #[test]
    fn message_ops_fields_parse() {
        let json = r#"{"id":"m1","from":"6281@s.whatsapp.net","fromMe":true,"body":"x","isEdited":true,"isForwarded":true,"forwardingScore":3,"pinnedUntil":9999}"#;
        let msg = serde_json::from_str::<MessageDto>(json).unwrap().into_domain("acc", "6281@s.whatsapp.net");
        assert!(msg.is_edited && msg.is_forwarded && msg.forwarding_score == 3);
        assert_eq!(msg.pinned_until, Some(9999));
    }

    #[test]
    fn message_sender_placeholder_heals() {
        let json = r#"{
            "id": "m1", "from": "120363000000000001@g.us",
            "to": "120363000000000001@g.us", "fromMe": false, "body": "halo",
            "senderJid": "621234567890123@lid",
            "senderName": "621234567890123",
            "senderPhone": "+621234567890123",
            "quotedSender": "987654321098765@lid"
        }"#;
        let msg = serde_json::from_str::<MessageDto>(json)
            .unwrap()
            .into_domain("acc", "120363000000000001@g.us");
        assert_eq!(msg.sender_name.as_deref(), Some("Pengguna WhatsApp"));
        assert_eq!(msg.sender_phone, None);
        assert_eq!(msg.quoted_sender.as_deref(), Some("Pengguna WhatsApp"));
    }

    #[test]
    fn overview_dto_maps_muted_until_and_channel_flag() {
        // Issue 3: mutedUntil 0/-1/ts dan isChannel eksplisit false
        // (sudah leave) tidak boleh dihidupkan suffix @newsletter.
        let json = r#"{"id":"120363000000000001@newsletter","name":"Saluran","archived":false,"pinned":false,"isChannel":false,"mutedUntil":-1}"#;
        let dto: ChatOverviewDto = serde_json::from_str(json).unwrap();
        let chat = dto.into_domain("acc-1");
        assert!(!chat.is_channel);
        assert_eq!(chat.muted_until, Some(-1));

        let json2 = r#"{"id":"120363000000000002@newsletter","name":"Saluran 2","mutedUntil":0}"#;
        let dto2: ChatOverviewDto = serde_json::from_str(json2).unwrap();
        let chat2 = dto2.into_domain("acc-1");
        assert!(
            chat2.is_channel,
            "tanpa field isChannel, suffix jadi fallback"
        );
        assert_eq!(chat2.muted_until, None);
    }

    #[test]
    fn send_text_request_serializes_structured_reply() {
        let req = SendTextRequest {
            session: "default",
            chat_id: "120363000000000000@g.us",
            text: "balasan",
            reply_to_id: Some("STANZA1"),
            reply_to_sender: Some("123456789012345@lid"),
            reply_to_sender_name: Some("Nama Tampilan"),
            reply_to_body: Some("[Foto] liburan"),
            reply_to_type: Some("image"),
            reply_to_caption: Some("liburan"),
            reply_to_file_name: None,
            reply_to_mime_type: Some("image/jpeg"),
            reply_to_duration_s: None,
        };
        let json = serde_json::to_value(&req).unwrap();
        assert_eq!(json["replyToId"], "STANZA1");
        // Participant adalah JID LID, nama hanya label tampilan terpisah.
        assert_eq!(json["replyToSender"], "123456789012345@lid");
        assert_eq!(json["replyToSenderName"], "Nama Tampilan");
        assert_eq!(json["replyToType"], "image");
        assert_eq!(json["replyToCaption"], "liburan");
        assert!(json.get("replyToFileName").is_none());
    }
}

/// Saluran WAHA resmi `GET /api/{session}/channels`.
#[derive(Debug, Clone, Deserialize)]
pub struct ChannelDto {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(rename = "subscribersCount", default)]
    pub subscribers_count: Option<i64>,
}

impl ChannelDto {
    pub fn into_domain(self, account_id: &str) -> Chat {
        Chat {
            account_id: account_id.to_string(),
            chat_id: self.id.clone(),
            name: self
                .name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| display_label_for_jid(&self.id)),
            description: self.description.filter(|d| !d.trim().is_empty()),
            participant_count: self.subscribers_count.unwrap_or(0),
            is_channel: true,
            ..Default::default()
        }
    }
}

/// Kontak WAHA resmi `GET /api/contacts/all|?contactId=`.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct ContactDto {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(rename = "pushName", default)]
    pub push_name: Option<String>,
    #[serde(rename = "shortName", default)]
    pub short_name: Option<String>,
    #[serde(rename = "isMyContact", default)]
    pub is_my_contact: bool,
    #[serde(rename = "isBlocked", default)]
    pub is_blocked: bool,
}

impl ContactDto {
    /// Nama tersimpan menang atas pushName; tanpa keduanya None
    /// (UI menampilkan nomor/label jujur, bukan nama karangan).
    pub fn display_name(&self) -> Option<String> {
        self.name
            .clone()
            .filter(|n| !n.trim().is_empty() && !is_placeholder_name(n, &self.id))
            .or_else(|| self.short_name.clone().filter(|n| !n.trim().is_empty()))
            .or_else(|| self.push_name.clone().filter(|n| !n.trim().is_empty()))
    }
}

/// Urai respons grup WAHA resmi `GET /api/{session}/groups/{groupId}`
/// (dan varian snake_case engine tertanam) menjadi GroupMetadata.
/// Bentuk peserta beda per engine: `admin: "admin"|"superadmin"|null`
/// (NOWEB/GOWS), `isAdmin/isSuperAdmin` bool (WEBJS), atau `role`.
/// Relasi komunitas tidak ada di WAHA resmi -> None, bukan karangan.
pub fn parse_group_metadata(value: &Value, fallback_jid: &str) -> GroupMetadata {
    let get_str = |keys: &[&str]| -> Option<String> {
        keys.iter()
            .find_map(|k| value.get(*k).and_then(|v| v.as_str()))
            .map(|s| s.to_string())
            .filter(|s| !s.trim().is_empty())
    };
    let chat_id = get_str(&["chat_id", "id", "jid"]).unwrap_or_else(|| fallback_jid.to_string());
    let mut members = Vec::new();
    if let Some(list) = value.get("participants").or_else(|| value.get("members")) {
        if let Some(arr) = list.as_array() {
            for item in arr {
                let jid = item
                    .get("jid")
                    .or_else(|| item.get("id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                if jid.is_empty() {
                    continue;
                }
                let admin_field = item.get("admin").and_then(|v| v.as_str());
                let role_field = item.get("role").and_then(|v| v.as_str());
                let is_admin = matches!(admin_field, Some("admin") | Some("superadmin"))
                    || matches!(
                        role_field,
                        Some("ADMIN") | Some("SUPERADMIN") | Some("admin")
                    )
                    || item
                        .get("is_admin")
                        .or_else(|| item.get("isAdmin"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
                    || item
                        .get("isSuperAdmin")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                let name = item
                    .get("name")
                    .or_else(|| item.get("pushName"))
                    .or_else(|| item.get("notifyName"))
                    .and_then(|v| v.as_str())
                    .filter(|n| !n.trim().is_empty() && !is_placeholder_name(n, &jid))
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| {
                        format_phone_from_jid(&jid).unwrap_or_else(|| display_label_for_jid(&jid))
                    });
                let phone = item
                    .get("phone")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| s.to_string())
                    .or_else(|| format_phone_from_jid(&jid))
                    .unwrap_or_default();
                let is_super_admin = matches!(admin_field, Some("superadmin"))
                    || matches!(role_field, Some("SUPERADMIN") | Some("superadmin"))
                    || item
                        .get("isSuperAdmin")
                        .or_else(|| item.get("is_super_admin"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                members.push(GroupMember {
                    jid,
                    name,
                    phone,
                    is_admin,
                    is_super_admin,
                    error: 0,
                });
            }
        }
    }
    let participant_count = value
        .get("participant_count")
        .or_else(|| value.get("participantCount"))
        .or_else(|| value.get("size"))
        .and_then(|v| v.as_u64())
        .map(|v| v as usize)
        .filter(|v| *v > 0)
        .unwrap_or_else(|| members.len());
    GroupMetadata {
        chat_id,
        name: get_str(&["name", "subject"]).unwrap_or_default(),
        description: get_str(&["description", "desc", "topic"]).unwrap_or_default(),
        community_jid: get_str(&["community_jid", "communityJid", "linkedParentJid"]),
        community_name: get_str(&["community_name", "communityName"]),
        participant_count,
        members,
        is_announcement: value
            .get("is_announcement")
            .or_else(|| value.get("isAnnouncement"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        can_add_group: value
            .get("can_add_group")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        // Field admin/komunitas baru: WAHA resmi tidak melaporkannya di
        // respons ini -> default jujur (false/kosong), bukan karangan.
        ..Default::default()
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
