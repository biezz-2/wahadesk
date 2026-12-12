use crate::models::ConnectionKind;
use thiserror::Error;
use url::{Host, Url};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PolicyError {
    #[error("URL tidak dapat diurai: {0}")]
    ParseError(String),
    #[error("URL tidak boleh berisi kredensial (username/password)")]
    CredentialsInUrl,
    #[error("URL tidak boleh berisi query string atau fragment")]
    QueryOrFragmentNotAllowed,
    #[error("Mode Local hanya menerima IP loopback literal (127.0.0.1 atau [::1]); gunakan 127.0.0.1 bukan 'localhost'")]
    LocalhostNameRejected,
    #[error("Mode Local hanya menerima alamat loopback literal (127.0.0.1 atau [::1])")]
    LocalNonLoopbackRejected,
    #[error("Mode Local hanya menerima skema http atau https")]
    LocalInvalidScheme,
    #[error("Mode Remote wajib menggunakan HTTPS")]
    RemoteRequiresHttps,
    #[error("URL harus memiliki host yang valid")]
    MissingHost,
    #[error("Nama sesi tidak valid (hanya huruf, angka, '-', '_', panjang 1-64 karakter)")]
    InvalidSessionName,
}

/// Validates endpoint URL according to FR-002 and Bagian 9 (9 acceptance cases).
/// Uses `Url::host()` matching `Host::Ipv4` / `Host::Ipv6` so IPv6 `[::1]` works properly (fixes A5).
pub fn validate_endpoint_url(raw: &str, mode: ConnectionKind) -> Result<Url, PolicyError> {
    let trimmed = raw.trim();
    let url = Url::parse(trimmed).map_err(|e| PolicyError::ParseError(e.to_string()))?;

    if !url.username().is_empty() || url.password().is_some() {
        return Err(PolicyError::CredentialsInUrl);
    }

    if url.query().is_some() || url.fragment().is_some() {
        return Err(PolicyError::QueryOrFragmentNotAllowed);
    }

    let host = url.host().ok_or(PolicyError::MissingHost)?;

    match mode {
        ConnectionKind::Local => {
            if url.scheme() != "http" && url.scheme() != "https" {
                return Err(PolicyError::LocalInvalidScheme);
            }
            match host {
                Host::Ipv4(ip) if ip.is_loopback() => Ok(url),
                Host::Ipv6(ip) if ip.is_loopback() => Ok(url),
                Host::Domain(domain) if domain.eq_ignore_ascii_case("localhost") => {
                    Err(PolicyError::LocalhostNameRejected)
                }
                _ => Err(PolicyError::LocalNonLoopbackRejected),
            }
        }
        ConnectionKind::Remote => {
            if url.scheme() != "https" {
                return Err(PolicyError::RemoteRequiresHttps);
            }
            Ok(url)
        }
    }
}

/// Validates WAHA session name against allowlist `^[A-Za-z0-9_-]{1,64}$` to prevent path traversal (fixes A9).
pub fn validate_session_name(name: &str) -> Result<&str, PolicyError> {
    if name.is_empty() || name.len() > 64 {
        return Err(PolicyError::InvalidSessionName);
    }
    if name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        Ok(name)
    } else {
        Err(PolicyError::InvalidSessionName)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_policy_cases_1_to_8() {
        // 1. http://127.0.0.1:3000 (Local) -> Accepted
        assert!(validate_endpoint_url("http://127.0.0.1:3000", ConnectionKind::Local).is_ok());

        // 2. http://[::1]:3000 (Local) -> Accepted (fixes A5)
        assert!(validate_endpoint_url("http://[::1]:3000", ConnectionKind::Local).is_ok());

        // 3. http://localhost:3000 (Local) -> Rejected, suggests 127.0.0.1
        let err =
            validate_endpoint_url("http://localhost:3000", ConnectionKind::Local).unwrap_err();
        assert_eq!(err, PolicyError::LocalhostNameRejected);
        assert!(err.to_string().contains("127.0.0.1"));

        // 4. http://192.168.1.10:3000 (Local) -> Rejected
        assert_eq!(
            validate_endpoint_url("http://192.168.1.10:3000", ConnectionKind::Local).unwrap_err(),
            PolicyError::LocalNonLoopbackRejected
        );

        // 5. http://waha.example.com (Remote) -> Rejected, not HTTPS
        assert_eq!(
            validate_endpoint_url("http://waha.example.com", ConnectionKind::Remote).unwrap_err(),
            PolicyError::RemoteRequiresHttps
        );

        // 6. https://waha.example.com (Remote) -> Accepted
        assert!(validate_endpoint_url("https://waha.example.com", ConnectionKind::Remote).is_ok());

        // 7. https://user:pass@waha.example.com (Remote) -> Rejected, credentials in URL
        assert_eq!(
            validate_endpoint_url("https://user:pass@waha.example.com", ConnectionKind::Remote)
                .unwrap_err(),
            PolicyError::CredentialsInUrl
        );

        // 8. https://waha.example.com/?x-api-key=abc (Remote) -> Rejected, query in URL
        assert_eq!(
            validate_endpoint_url(
                "https://waha.example.com/?x-api-key=abc",
                ConnectionKind::Remote
            )
            .unwrap_err(),
            PolicyError::QueryOrFragmentNotAllowed
        );
    }

    #[test]
    fn session_name_blocks_path_traversal() {
        assert!(validate_session_name("default").is_ok());
        assert!(validate_session_name("akun_bisnis-01").is_ok());
        assert!(validate_session_name("../admin").is_err());
        assert!(validate_session_name("a/b").is_err());
        assert!(validate_session_name("").is_err());
        assert!(validate_session_name(&"a".repeat(65)).is_err());
    }
}
