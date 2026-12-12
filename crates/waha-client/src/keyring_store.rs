use thiserror::Error;

const SERVICE_NAME: &str = "wahadesk";

#[derive(Debug, Error)]
pub enum KeyringError {
    #[error(
        "OS Keyring tidak tersedia ({0}). WahaDesk menolak menyimpan API key sebagai plaintext (FR-003). \
         Di Linux, pastikan daemon Secret Service (gnome-keyring atau KWallet) aktif."
    )]
    Unavailable(String),
    #[error("API key belum tersimpan di OS Keyring untuk entri '{0}'")]
    NotFound(String),
    #[error("API key tidak boleh kosong")]
    EmptySecret,
}

/// Platform-native OS Keyring wrapper (FR-003, fixes A1).
/// Must NEVER be called on the UI render thread (fixes A4).
#[derive(Debug, Clone, Default)]
pub struct KeyringStore;

impl KeyringStore {
    pub fn new() -> Self {
        Self
    }

    pub fn save_secret(&self, entry_key: &str, secret: &str) -> Result<(), KeyringError> {
        if secret.trim().is_empty() {
            return Err(KeyringError::EmptySecret);
        }
        let entry = keyring::Entry::new(SERVICE_NAME, entry_key)
            .map_err(|e| KeyringError::Unavailable(e.to_string()))?;
        entry
            .set_password(secret)
            .map_err(|e| KeyringError::Unavailable(e.to_string()))
    }

    pub fn load_secret(&self, entry_key: &str) -> Result<String, KeyringError> {
        let entry = keyring::Entry::new(SERVICE_NAME, entry_key)
            .map_err(|e| KeyringError::Unavailable(e.to_string()))?;
        match entry.get_password() {
            Ok(secret) => Ok(secret),
            Err(keyring::Error::NoEntry) => Err(KeyringError::NotFound(entry_key.to_string())),
            Err(e) => Err(KeyringError::Unavailable(e.to_string())),
        }
    }

    pub fn delete_secret(&self, entry_key: &str) -> Result<(), KeyringError> {
        let entry = keyring::Entry::new(SERVICE_NAME, entry_key)
            .map_err(|e| KeyringError::Unavailable(e.to_string()))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(KeyringError::Unavailable(e.to_string())),
        }
    }
}
