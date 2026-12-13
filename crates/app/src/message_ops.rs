//! Validasi + parser event operasi pesan (edit/hapus/teruskan/semat/
//! polling/lokasi/kontak/GIF). Murni & teruji; worker/UI memakai ini agar
//! aturan tidak berbeda antarlapisan.
use serde_json::Value;
use wahadesk_core::{Message, MessageDirection};

pub const EDIT_WINDOW_SECS: i64 = 15 * 60;
pub const PIN_DURATIONS: [i64; 3] = [86_400, 604_800, 2_592_000];
pub const MAX_PINNED_PER_CHAT: i64 = 3;

fn real_id(id: &str) -> bool {
    !id.trim().is_empty() && !id.starts_with("local-")
}

/// Edit hanya teks sendiri, belum ditarik, id nyata, dalam 15 menit.
pub fn can_edit(msg: &Message, now_ts: i64) -> Result<(), String> {
    if msg.direction != MessageDirection::Outbound {
        return Err("Hanya pesan Anda sendiri yang bisa diedit.".into());
    }
    if msg.msg_type != "text" {
        return Err("Hanya pesan teks yang bisa diedit.".into());
    }
    if msg.is_revoked {
        return Err("Pesan yang sudah dihapus tidak bisa diedit.".into());
    }
    if !real_id(&msg.message_id) {
        return Err("Pesan belum terkirim; tunggu sampai terkirim untuk mengedit.".into());
    }
    if msg.timestamp > 0 && now_ts - msg.timestamp > EDIT_WINDOW_SECS {
        return Err("Batas edit 15 menit sudah lewat.".into());
    }
    Ok(())
}

pub fn validate_edit_text(text: &str) -> Result<String, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("Teks edit tidak boleh kosong.".into());
    }
    Ok(t.to_string())
}

/// Hapus untuk semua: pesan sendiri, atau pesan orang lain di grup bila
/// pemanggil admin (engine/WhatsApp yang menolak bila bukan admin;
/// `sender_jid` wajib untuk jalur admin).
pub fn can_revoke(msg: &Message, is_group: bool) -> Result<Option<String>, String> {
    if msg.is_revoked {
        return Err("Pesan sudah dihapus untuk semua.".into());
    }
    if !real_id(&msg.message_id) {
        return Err("Pesan belum terkirim; tidak bisa dihapus untuk semua.".into());
    }
    if msg.direction == MessageDirection::Outbound {
        return Ok(None);
    }
    if is_group {
        return match msg.sender_jid.clone().filter(|s| s.contains('@')) {
            Some(jid) => Ok(Some(jid)),
            None => Err("Pengirim pesan grup tidak diketahui; hapus admin tidak bisa dilakukan.".into()),
        };
    }
    Err("Hanya pesan Anda sendiri yang bisa dihapus untuk semua di chat pribadi.".into())
}

pub fn validate_pin_duration(duration_secs: i64) -> Result<i64, String> {
    if PIN_DURATIONS.contains(&duration_secs) {
        Ok(duration_secs)
    } else {
        Err("Durasi semat harus 24 jam, 7 hari, atau 30 hari.".into())
    }
}

pub fn validate_poll(name: &str, options: &[String], multiple: bool) -> Result<(String, Vec<String>, i64), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Pertanyaan polling tidak boleh kosong.".into());
    }
    let opts: Vec<String> = options.iter().map(|o| o.trim().to_string()).filter(|o| !o.is_empty()).collect();
    if opts.len() < 2 {
        return Err("Polling butuh minimal 2 pilihan.".into());
    }
    if opts.len() > 12 {
        return Err("Polling maksimal 12 pilihan.".into());
    }
    let mut seen = std::collections::HashSet::new();
    if opts.iter().any(|o| !seen.insert(o.to_lowercase())) {
        return Err("Pilihan polling tidak boleh sama.".into());
    }
    Ok((name.to_string(), opts, if multiple { 0 } else { 1 }))
}

pub fn validate_location(lat: f64, lng: f64) -> Result<(), String> {
    if !lat.is_finite() || !(-90.0..=90.0).contains(&lat) {
        return Err("Lintang harus antara -90 dan 90.".into());
    }
    if !lng.is_finite() || !(-180.0..=180.0).contains(&lng) {
        return Err("Bujur harus antara -180 dan 180.".into());
    }
    Ok(())
}

pub fn validate_contact(name: &str, phone: &str) -> Result<(String, String), String> {
    let name = name.trim();
    let digits: String = phone.chars().filter(|c| c.is_ascii_digit()).collect();
    if name.is_empty() {
        return Err("Nama kontak tidak boleh kosong.".into());
    }
    if digits.len() < 7 || digits.len() > 15 {
        return Err("Nomor kontak harus 7-15 digit (dengan kode negara).".into());
    }
    Ok((name.to_string(), digits))
}

/// Jenis kirim media untuk berkas: MP4 boleh jadi GIF (GifPlayback),
/// .gif mentah ditolak jujur (belum ada transcoding teruji).
pub fn media_kind_for_file(file_name: &str, requested: Option<&str>) -> Result<String, String> {
    let lower = file_name.to_lowercase();
    if lower.ends_with(".gif") {
        return Err("Berkas .gif mentah belum bisa dikirim sebagai GIF (konversi belum tersedia). Kirim MP4 sebagai GIF, atau .gif sebagai dokumen.".into());
    }
    if let Some(kind) = requested {
        if kind == "gif" && !lower.ends_with(".mp4") {
            return Err("GIF hanya bisa dari berkas MP4 (GifPlayback).".into());
        }
        return Ok(kind.to_string());
    }
    Ok(if lower.ends_with(".mp4") || lower.ends_with(".mov") || lower.ends_with(".webm") {
        "video".into()
    } else if [".png", ".jpg", ".jpeg", ".webp"].iter().any(|e| lower.ends_with(e)) {
        "image".into()
    } else {
        "document".into()
    })
}

fn s<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| v.get(*k).and_then(|x| x.as_str())).filter(|x| !x.trim().is_empty())
}

fn chat_of(v: &Value) -> String {
    s(v, &["chatId", "from", "to", "remoteJid"]).unwrap_or_default().to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditedEvent {
    pub chat_id: String,
    pub edited_message_id: String,
    pub action_id: String,
    pub body: String,
}

/// WAHA `message.edited`: payload.editedMessageId = id asli,
/// payload.body = teks baru, payload.id = id aksi edit.
pub fn parse_edited_payload(v: &Value) -> Option<EditedEvent> {
    let edited = s(v, &["editedMessageId", "messageId"])?;
    let body = v.get("body").and_then(|x| x.as_str())?;
    Some(EditedEvent {
        chat_id: chat_of(v),
        edited_message_id: edited.to_string(),
        action_id: s(v, &["id"]).unwrap_or(edited).to_string(),
        body: body.to_string(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevokedEvent {
    pub chat_id: String,
    pub revoked_message_id: String,
    pub action_id: String,
}

/// WAHA `message.revoked`: payload.revokedMessageId = id asli,
/// payload.after.id = id aksi revoke.
pub fn parse_revoked_payload(v: &Value) -> Option<RevokedEvent> {
    let revoked = s(v, &["revokedMessageId", "messageId"])?;
    let action = v
        .get("after")
        .and_then(|a| a.get("id"))
        .and_then(|x| x.as_str())
        .or_else(|| s(v, &["id"]))
        .unwrap_or(revoked);
    Some(RevokedEvent {
        chat_id: chat_of(v),
        revoked_message_id: revoked.to_string(),
        action_id: action.to_string(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedEvent {
    pub chat_id: String,
    pub message_id: String,
    pub pinned_until: Option<i64>,
    pub action_id: String,
}

pub fn parse_pinned_payload(v: &Value) -> Option<PinnedEvent> {
    let mid = s(v, &["messageId", "pinnedMessageId"])?;
    let until = v.get("pinnedUntil").and_then(|x| x.as_i64()).filter(|t| *t > 0);
    Some(PinnedEvent {
        chat_id: chat_of(v),
        message_id: mid.to_string(),
        pinned_until: until,
        action_id: s(v, &["id"]).unwrap_or(mid).to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn own_text(ts: i64) -> Message {
        Message {
            message_id: "ABC".into(),
            chat_id: "6281@s.whatsapp.net".into(),
            direction: MessageDirection::Outbound,
            msg_type: "text".into(),
            body: "halo".into(),
            timestamp: ts,
            ..Default::default()
        }
    }

    #[test]
    fn edit_window_and_ownership() {
        assert!(can_edit(&own_text(1_000), 1_000 + 900).is_ok());
        assert!(can_edit(&own_text(1_000), 1_000 + 901).is_err());
        let mut other = own_text(1_000);
        other.direction = MessageDirection::Inbound;
        assert!(can_edit(&other, 1_000).is_err());
        let mut local = own_text(1_000);
        local.message_id = "local-1".into();
        assert!(can_edit(&local, 1_000).is_err());
    }

    #[test]
    fn revoke_rules() {
        assert_eq!(can_revoke(&own_text(0), false).unwrap(), None);
        let mut other = own_text(0);
        other.direction = MessageDirection::Inbound;
        other.sender_jid = Some("6282@s.whatsapp.net".into());
        assert!(can_revoke(&other, false).is_err());
        assert_eq!(can_revoke(&other, true).unwrap().as_deref(), Some("6282@s.whatsapp.net"));
    }

    #[test]
    fn parses_waha_edited_and_revoked() {
        let e = parse_edited_payload(&json!({
            "id": "AKSI1", "editedMessageId": "ASLI1", "body": "baru",
            "chatId": "6281@s.whatsapp.net"
        })).unwrap();
        assert_eq!(e.edited_message_id, "ASLI1");
        assert_eq!(e.action_id, "AKSI1");
        assert_eq!(e.body, "baru");
        let r = parse_revoked_payload(&json!({
            "revokedMessageId": "ASLI2", "after": {"id": "AKSI2"},
            "chatId": "120363@g.us"
        })).unwrap();
        assert_eq!(r.revoked_message_id, "ASLI2");
        assert_eq!(r.action_id, "AKSI2");
    }

    #[test]
    fn poll_location_contact_gif_validation() {
        assert_eq!(validate_poll("Pilih?", &["A".into(), "B".into()], false).unwrap().2, 1);
        assert_eq!(validate_poll("Pilih?", &["A".into(), "B".into()], true).unwrap().2, 0);
        assert!(validate_poll("Pilih?", &["A".into(), "a".into()], false).is_err());
        assert!(validate_location(-6.2, 106.8).is_ok());
        assert!(validate_location(-91.0, 0.0).is_err());
        assert_eq!(validate_contact("Budi", "+62 812-3456-7890").unwrap().1, "6281234567890");
        assert!(media_kind_for_file("anim.gif", Some("gif")).is_err());
        assert_eq!(media_kind_for_file("anim.mp4", Some("gif")).unwrap(), "gif");
        assert!(validate_pin_duration(86_400).is_ok());
        assert!(validate_pin_duration(123).is_err());
    }
}
