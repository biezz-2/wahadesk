//! Identity helpers (issue 1+2): LID vs phone-number JIDs and placeholder
//! display names. A LID JID (`user@lid`) user-part is NOT a phone number.

pub const NEUTRAL_USER_LABEL: &str = "Pengguna WhatsApp";
pub const NEUTRAL_GROUP_LABEL: &str = "Grup";
pub const NEUTRAL_CHANNEL_LABEL: &str = "Saluran WhatsApp";

pub fn jid_server(jid: &str) -> Option<&str> {
    let (_, server) = jid.trim().rsplit_once('@')?;
    if server.is_empty() {
        None
    } else {
        Some(server)
    }
}

pub fn jid_user(jid: &str) -> &str {
    let user = jid.trim().split('@').next().unwrap_or("");
    user.split(':').next().unwrap_or(user)
}

pub fn is_phone_jid(jid: &str) -> bool {
    matches!(
        jid_server(jid),
        Some("s.whatsapp.net") | Some("c.us") | Some("hosted")
    )
}

pub fn is_lid_jid(jid: &str) -> bool {
    matches!(jid_server(jid), Some("lid") | Some("hosted.lid"))
}

/// Format a phone-number JID (`+62 812-3456-7890`); `None` for
/// LID/group/newsletter/broadcast so opaque digits never look like a phone.
pub fn format_phone_from_jid(jid: &str) -> Option<String> {
    if !is_phone_jid(jid) {
        return None;
    }
    let user = jid_user(jid);
    if user.is_empty() || !user.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if let Some(rest) = user.strip_prefix("62") {
        if (10..=15).contains(&user.len()) {
            return Some(match rest.len() {
                8.. => format!("+62 {}-{}-{}", &rest[..3], &rest[3..7], &rest[7..]),
                4..=7 => format!("+62 {}-{}", &rest[..3], &rest[3..]),
                _ => format!("+62 {rest}"),
            });
        }
    }
    Some(format!("+{user}"))
}

/// True when `name` has no real name information: empty, raw JID, chat id,
/// digit/phone-formatted string, or a neutral label.
pub fn is_placeholder_name(name: &str, chat_id: &str) -> bool {
    let n = name.trim();
    if n.is_empty() {
        return true;
    }
    if !chat_id.is_empty() && n == chat_id.trim() {
        return true;
    }
    if matches!(
        n,
        NEUTRAL_USER_LABEL | NEUTRAL_GROUP_LABEL | NEUTRAL_CHANNEL_LABEL | "Kontak" | "Status"
    ) {
        return true;
    }
    if n.contains('@') {
        return true;
    }
    let mut digits = 0usize;
    for c in n.chars() {
        match c {
            '0'..='9' => digits += 1,
            '+' | ' ' | '-' | '(' | ')' | '.' => {}
            _ => return false,
        }
    }
    digits >= 5
}

/// Display label when no real name is known: formatted phone for PN chats,
/// neutral labels otherwise (never LID digits).
pub fn display_label_for_jid(jid: &str) -> String {
    if let Some(phone) = format_phone_from_jid(jid) {
        return phone;
    }
    match jid_server(jid) {
        Some("g.us") => NEUTRAL_GROUP_LABEL.to_string(),
        Some("newsletter") => NEUTRAL_CHANNEL_LABEL.to_string(),
        Some("broadcast") if jid_user(jid) == "status" => "Status".to_string(),
        _ => NEUTRAL_USER_LABEL.to_string(),
    }
}

/// Real name beats placeholder; fresher real name wins; placeholder vs
/// placeholder takes the incoming derived label so digit names heal.
pub fn better_display_name(existing: &str, incoming: &str, chat_id: &str) -> String {
    let existing_ph = is_placeholder_name(existing, chat_id);
    let incoming_ph = is_placeholder_name(incoming, chat_id);
    if !existing_ph && incoming_ph {
        return existing.trim().to_string();
    }
    let inc = incoming.trim();
    if inc.is_empty() {
        display_label_for_jid(chat_id)
    } else {
        inc.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PN: &str = "6281234567890@s.whatsapp.net";
    const LID62: &str = "621234567890123@lid";

    #[test]
    fn formats_only_phone_jids() {
        assert_eq!(
            format_phone_from_jid(PN).as_deref(),
            Some("+62 812-3456-7890")
        );
        assert_eq!(
            format_phone_from_jid("6281234567890:4@s.whatsapp.net").as_deref(),
            Some("+62 812-3456-7890")
        );
        assert_eq!(
            format_phone_from_jid("6281234567890@c.us").as_deref(),
            Some("+62 812-3456-7890")
        );
        assert_eq!(
            format_phone_from_jid("14155552671@s.whatsapp.net").as_deref(),
            Some("+14155552671")
        );
        assert_eq!(format_phone_from_jid(LID62), None);
        assert_eq!(format_phone_from_jid("987654321098765@hosted.lid"), None);
        assert_eq!(format_phone_from_jid("120363000000000001@g.us"), None);
        assert_eq!(format_phone_from_jid("status@broadcast"), None);
    }

    #[test]
    fn placeholder_and_labels() {
        for p in [
            "",
            "6281234567890",
            "+62 812-3456-7890",
            PN,
            LID62,
            NEUTRAL_USER_LABEL,
        ] {
            assert!(is_placeholder_name(p, PN), "{p:?}");
        }
        for r in ["Joko Contoh", "Toko Berkah 88", "~Rina"] {
            assert!(!is_placeholder_name(r, PN), "{r:?}");
        }
        assert_eq!(display_label_for_jid(LID62), NEUTRAL_USER_LABEL);
        assert_eq!(display_label_for_jid(PN), "+62 812-3456-7890");
    }

    #[test]
    fn better_name_rules() {
        assert_eq!(
            better_display_name("Joko Contoh", "621234567890123", PN),
            "Joko Contoh"
        );
        assert_eq!(
            better_display_name("621234567890123", "Joko Contoh", PN),
            "Joko Contoh"
        );
        assert_eq!(
            better_display_name("Budi", "Joko Contoh", PN),
            "Joko Contoh"
        );
        assert_eq!(
            better_display_name("621234567890123", NEUTRAL_USER_LABEL, LID62),
            NEUTRAL_USER_LABEL
        );
    }
}
