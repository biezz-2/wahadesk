//! F11-04: Checksum-verified update manifest parser and SHA-256 artifact verifier.
//! Ensures WahaDesk never executes or applies an installer/binary whose SHA-256 hash
//! does not match the signed release manifest (`SHA256SUMS.txt`).

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateManifestEntry {
    pub filename: String,
    pub sha256_hex: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum UpdateVerifyError {
    #[error("Format manifest SHA-256 tidak valid pada baris {line}: {detail}")]
    InvalidManifestLine { line: usize, detail: String },
    #[error("Berkas '{0}' tidak ditemukan di manifest SHA256SUMS.txt")]
    MissingManifestEntry(String),
    #[error("Checksum SHA-256 tidak cocok! Diharapkan {expected}, aktual {actual}")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("Gagal membaca berkas pembaruan: {0}")]
    Io(String),
}

/// Computes lowercase hex SHA-256 digest of a byte slice.
pub fn sha256_hex_of_bytes(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Computes lowercase hex SHA-256 digest of a file on disk using streaming reads.
pub fn sha256_hex_of_file(path: &Path) -> Result<String, UpdateVerifyError> {
    let mut file = std::fs::File::open(path).map_err(|e| UpdateVerifyError::Io(e.to_string()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| UpdateVerifyError::Io(e.to_string()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    Ok(out)
}

/// Parses a standard `SHA256SUMS.txt` file (`<64-hex>  <filename>` or `<64-hex> *<filename>`).
pub fn parse_sha256_manifest(
    manifest: &str,
) -> Result<Vec<UpdateManifestEntry>, UpdateVerifyError> {
    let mut entries = Vec::new();
    for (idx, raw_line) in manifest.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let hash = parts.next().unwrap_or("").trim().to_ascii_lowercase();
        let rest = parts
            .next()
            .unwrap_or("")
            .trim()
            .trim_start_matches('*')
            .trim();
        if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(UpdateVerifyError::InvalidManifestLine {
                line: idx + 1,
                detail: "hash harus 64 karakter heksadesimal".into(),
            });
        }
        if rest.is_empty() || rest.contains("..") || rest.contains('/') || rest.contains('\\') {
            return Err(UpdateVerifyError::InvalidManifestLine {
                line: idx + 1,
                detail: "nama berkas harus satu segmen tanpa path traversal".into(),
            });
        }
        entries.push(UpdateManifestEntry {
            filename: rest.to_string(),
            sha256_hex: hash,
        });
    }
    Ok(entries)
}

/// Verifies a local file against an expected 64-char SHA-256 hex string using constant-time compare.
pub fn verify_file_checksum(path: &Path, expected_hex: &str) -> Result<(), UpdateVerifyError> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    let actual = sha256_hex_of_file(path)?;
    if !constant_time_hex_eq(&actual, &expected) {
        return Err(UpdateVerifyError::ChecksumMismatch { expected, actual });
    }
    Ok(())
}

/// Verifies a downloaded update file against the matching entry in `SHA256SUMS.txt`.
pub fn verify_update_artifact(
    artifact_path: &Path,
    expected_filename: &str,
    manifest_text: &str,
) -> Result<(), UpdateVerifyError> {
    let entries = parse_sha256_manifest(manifest_text)?;
    let entry = entries
        .iter()
        .find(|e| e.filename == expected_filename)
        .ok_or_else(|| UpdateVerifyError::MissingManifestEntry(expected_filename.to_string()))?;
    verify_file_checksum(artifact_path, &entry.sha256_hex)
}

fn constant_time_hex_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f11_04_updater_accepts_valid_checksum_and_rejects_tampered_artifact() {
        let dir = std::env::temp_dir().join(format!("wahadesk_upd_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let bin_path = dir.join("WahaDesk-Setup-0.2.0.exe");
        let payload = b"WahaDesk signed release binary payload v0.2.0";
        std::fs::write(&bin_path, payload).unwrap();

        let good_hash = sha256_hex_of_bytes(payload);
        let manifest = format!(
            "# WahaDesk Official Release Checksums\n{good_hash}  WahaDesk-Setup-0.2.0.exe\n"
        );

        // Valid payload passes
        assert!(verify_update_artifact(&bin_path, "WahaDesk-Setup-0.2.0.exe", &manifest).is_ok());

        // Tampering a single byte MUST fail with ChecksumMismatch!
        std::fs::write(
            &bin_path,
            b"WahaDesk TAMPERED release binary payload v0.2.0",
        )
        .unwrap();
        let err =
            verify_update_artifact(&bin_path, "WahaDesk-Setup-0.2.0.exe", &manifest).unwrap_err();
        assert!(matches!(err, UpdateVerifyError::ChecksumMismatch { .. }));

        // Path traversal in manifest filename is rejected
        let bad_manifest = format!("{good_hash}  ../evil.exe\n");
        assert!(matches!(
            parse_sha256_manifest(&bad_manifest),
            Err(UpdateVerifyError::InvalidManifestLine { .. })
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
