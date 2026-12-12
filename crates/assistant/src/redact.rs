//! F9-S07 & F9-S03: Sensitive data redaction (OTP, payment cards, tokens) before sending to any AI provider,
//! plus hidden/bidirectional control character detection for approval cards.

/// Redacts OTP codes, credit/debit card numbers (Luhn-verified 13–19 digits), and API/Bearer tokens
/// from text before it leaves the machine to an AI provider (F9-S07, default ON).
pub fn redact_sensitive_for_llm(input: &str) -> String {
    let mut out = redact_tokens(input);
    out = redact_card_numbers(&out);
    out = redact_otps(&out);
    out
}

/// Detects invisible / spoofable Unicode characters (zero-width spaces, bidi overrides, soft hyphens)
/// so the F9-S03 approval card explicitly warns the user before sending.
pub fn detect_hidden_characters(text: &str) -> Vec<(usize, char)> {
    text.char_indices()
        .filter(|&(_, ch)| {
            matches!(
                ch,
                '\u{200B}'..='\u{200F}'
                    | '\u{202A}'..='\u{202E}'
                    | '\u{2060}'..='\u{206F}'
                    | '\u{FEFF}'
                    | '\u{00AD}'
            )
        })
        .collect()
}

/// F9-S06: Sanitizes assistant output so markdown image tags `![alt](https://...)` cannot auto-load
/// remote URLs; converts them to explicit plain-text URLs that only open on manual click.
pub fn neutralize_auto_loaded_images(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut rest = markdown;
    while let Some(idx) = rest.find("![") {
        out.push_str(&rest[..idx]);
        let after_bang = &rest[idx + 2..];
        if let Some(close_br) = after_bang.find("](") {
            let alt = &after_bang[..close_br];
            let after_paren = &after_bang[close_br + 2..];
            if let Some(close_p) = after_paren.find(')') {
                let url = &after_paren[..close_p];
                out.push_str("[Gambar jarak jauh tidak dimuat otomatis: ");
                if !alt.is_empty() {
                    out.push_str(alt);
                    out.push_str(" — ");
                }
                out.push_str(url);
                out.push(']');
                rest = &after_paren[close_p + 1..];
                continue;
            }
        }
        out.push_str("![");
        rest = after_bang;
    }
    out.push_str(rest);
    out
}

fn redact_tokens(input: &str) -> String {
    let prefixes = [
        "sk-ant-", "sk-proj-", "sk-", "ghp_", "gho_", "ghu_", "AIza", "xoxb-", "xoxp-", "eyJhbGci",
    ];
    let mut result = String::with_capacity(input.len());
    let mut i = 0usize;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        let rest = &input[i..];
        // Bearer <token>
        if rest.len() >= 7 && rest[..7].eq_ignore_ascii_case("bearer ") {
            result.push_str("Bearer [TOKEN-TERENSOR]");
            i += 7;
            while i < bytes.len() && !input[i..].starts_with(char::is_whitespace) {
                let ch = input[i..].chars().next().unwrap();
                i += ch.len_utf8();
            }
            continue;
        }
        let matched_prefix = prefixes.iter().find(|p| rest.starts_with(**p));
        if let Some(pref) = matched_prefix {
            let mut end = i + pref.len();
            while end < bytes.len() {
                let ch = input[end..].chars().next().unwrap();
                if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.') {
                    end += ch.len_utf8();
                } else {
                    break;
                }
            }
            if end - i >= 12 {
                result.push_str("[TOKEN-TERENSOR]");
                i = end;
                continue;
            }
        }
        let ch = rest.chars().next().unwrap();
        result.push(ch);
        i += ch.len_utf8();
    }
    result
}

fn luhn_valid(digits: &str) -> bool {
    let mut sum = 0u32;
    let mut double = false;
    for ch in digits.chars().rev() {
        let Some(mut d) = ch.to_digit(10) else {
            return false;
        };
        if double {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
        double = !double;
    }
    sum.is_multiple_of(10)
}

fn redact_card_numbers(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let mut end = i;
            let mut digits = String::new();
            while end < bytes.len() {
                let b = bytes[end];
                if b.is_ascii_digit() {
                    digits.push(b as char);
                    end += 1;
                } else if (b == b' ' || b == b'-')
                    && end + 1 < bytes.len()
                    && bytes[end + 1].is_ascii_digit()
                {
                    end += 1;
                } else {
                    break;
                }
            }
            if (13..=19).contains(&digits.len()) && luhn_valid(&digits) {
                out.push_str("[KARTU-TERENSOR]");
                i = end;
                continue;
            } else {
                out.push_str(&input[i..end]);
                i = end;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_otps(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let otp_context = lower.contains("otp")
        || lower.contains("kode verifikasi")
        || lower.contains("verification code")
        || lower.contains("kode keamanan")
        || lower.contains("pin ")
        || lower.contains("one-time")
        || lower.contains("jangan bagikan");
    if !otp_context {
        return input.to_string();
    }

    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let mut end = i;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            let len = end - i;
            if (4..=8).contains(&len) {
                out.push_str("[OTP-TERENSOR]");
            } else {
                out.push_str(&input[i..end]);
            }
            i = end;
        } else {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}
