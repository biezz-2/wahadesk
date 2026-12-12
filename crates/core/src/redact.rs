use std::fmt;

/// Secret wrapper whose `Debug` and `Display` implementations always emit `[REDACTED]`
/// so API keys and tokens never leak into logs, tracing spans, or panic output (S-04).
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose_secret(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<String> for SecretString {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for SecretString {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl fmt::Display for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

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

    #[test]
    fn secret_string_redacts_debug_and_display() {
        let secret = SecretString::new("waha-live-secret-998877");
        assert_eq!(format!("{secret:?}"), "[REDACTED]");
        assert_eq!(format!("{secret}"), "[REDACTED]");
        assert_eq!(secret.expose_secret(), "waha-live-secret-998877");
    }
}
