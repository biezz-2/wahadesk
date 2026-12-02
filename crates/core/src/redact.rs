/// Redacts any secret value completely for structured logging (NFR-07).
pub fn redact_secret(_secret: &str) -> &'static str {
    "[REDACTED]"
}

/// Masks phone numbers or WhatsApp JIDs (e.g. `6281234567890@c.us` -> `6281***7890@c.us`)
/// so diagnostics and logs never expose full phone numbers (FR-021, NFR-07).
pub fn mask_identifier(input: &str) -> String {
    let (local, suffix) = match input.split_once('@') {
        Some((l, r)) => (l, Some(r)),
        None => (input, None),
    };

    let chars: Vec<char> = local.chars().collect();
    let masked_local = if chars.len() <= 4 {
        "***".to_string()
    } else if chars.len() <= 8 {
        let prefix: String = chars[..2].iter().collect();
        let tail: String = chars[chars.len() - 2..].iter().collect();
        format!("{prefix}***{tail}")
    } else {
        let prefix: String = chars[..4].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{prefix}***{tail}")
    };

    match suffix {
        Some(s) => format!("{masked_local}@{s}"),
        None => masked_local,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_phone_and_jid_without_leaking_middle_digits() {
        assert_eq!(mask_identifier("6281234567890@c.us"), "6281***7890@c.us");
        assert_eq!(mask_identifier("1234"), "***");
        assert_eq!(redact_secret("super-secret-api-key"), "[REDACTED]");
    }
}
