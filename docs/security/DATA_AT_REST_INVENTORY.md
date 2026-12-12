# WahaDesk Data-at-Rest Inventory & Encryption Design (S-02)

Tanggal: 2026-12-10

## 1. Inventarisasi Lokasi Data Sensitif

| Lokasi | Pemilik | Isi Data Sensitif | Status Saat Ini |
|---|---|---|---|
| `wahadesk.db` (beserta `-wal`, `-shm`) | Rust (`crates/storage`, `sqlx` SQLite) | Daftar instance, akun (`me_id`, `display_name`), chat, isi pesan, preview, metadata media, `security_events` | **Plaintext**. `PRAGMA secure_delete = ON` hanya menimpa halaman yang dihapus, bukan enkripsi at-rest. Permission `0o600` hanya di Unix. |
| `engine-session.db`, `engine-session-<name>.db` | Go (`engine/wahadesk-engine`, `whatsmeow` + `modernc.org/sqlite`) | Identity key WhatsApp, Signal pre-keys, session keys, device pairing state, contact store | **Plaintext**. |
| `engine-cache-v2.db` (dan legacy `engine-cache.db`) | Go (`engine/wahadesk-engine`, `modernc.org/sqlite`) | Salinan chat, pesan, `media_proto_b64` (termasuk media decryption keys!), `media_thumb_b64`, sticker index | **Plaintext**. |
| `media/` (`downloads/`, `stickers/`, `avatars/`) | Rust & Go | Gambar, video, voice note, dokumen, avatar kontak | **Plaintext** di filesystem lokal. |
| OS Keyring (`wahadesk:<instance_id>`) | Rust (`crates/waha-client/src/keyring_store.rs`) | API key instance WAHA Local/Remote | **Terenkripsi oleh OS** (Windows Credential Manager / macOS Keychain / Linux Secret Service). |

## 2. Kendala Kompatibilitas Driver (Wajib Diaudit Sebelum Implementasi)

1. **Rust (`sqlx 0.8` + `libsqlite3-sys`)**:
   - `sqlx` default memakai `libsqlite3-sys` tanpa SQLCipher. Untuk mengaktifkan SQLCipher di Rust, perlu menguji kompilasi `libsqlite3-sys` dengan fitur `bundled-sqlcipher-vendored-openssl` (terutama cross-compile Windows MSVC/MinGW + Linux + macOS) atau memakai `rusqlite` dengan `bundled-sqlcipher`.
2. **Go (`modernc.org/sqlite v1.64.0` pada `wahadesk-engine`)**:
   - `modernc.org/sqlite` adalah port C-to-Go pure Go dan **tidak mendukung SQLCipher secara native**.
   - Untuk mengenkripsi `engine-session*.db` dan `engine-cache-v2.db`, pilihannya adalah:
     - Beralih ke driver Go SQLite dengan CGo + SQLCipher (misal `github.com/mutecomm/go-sqlcipher/v4`), yang memerlukan toolchain CGo pada CI Windows/macOS/Linux; **atau**
     - Memindahkan ownership penuh penyimpanan pesan & media ke daemon Rust terenkripsi pada fase Daemon (`wahadeskd`) dan meminimalkan/mengenkripsi file session Go melalui OS-level encrypted container / DPAPI-wrapped key.

## 3. Strategi Mitigasi Bertahap

1. **Mitigasi Jangka Pendek (OS-Level)**:
   - Wajibkan Full-Disk Encryption (BitLocker pada Windows, FileVault pada macOS, LUKS pada Linux).
   - Terapkan ACL user-only pada folder data (`%APPDATA%\wahadesk` / `XDG_DATA_HOME/wahadesk`) di Windows maupun Unix.
   - Hapus `engine-cache.db` legacy secara aman setelah migrasi ke `engine-cache-v2.db` diverifikasi.
2. **Key Management**:
   - Simpan 256-bit Data Encryption Key (DEK) per database/profil di **OS Keyring** (jangan pernah di `wahadesk.db` atau env var persisten).
   - Gunakan mekanisme **non-destructive migration**: buat database baru terenkripsi, ekspor-impor via `sqlcipher_export()`, verifikasi integritas baris, baru ganti file lama dengan backup terenkripsi sementara yang langsung dihapus aman setelah verifikasi.
3. **Enkripsi Media Cache**:
   - Enkripsi file media di `media/downloads/` menggunakan AEAD (`XChaCha20-Poly1305` atau `AES-256-GCM`) dengan DEK dari OS Keyring, dan dekripsi ke memory buffer (untuk gambar/lightbox) atau file sementara berumur pendek yang dihapus saat viewer ditutup.
4. **Rotasi & Pemulihan Key**:
   - Sediakan perintah rotasi key (`PRAGMA rekey`) untuk SQLCipher dan key versioning pada header file media terenkripsi.
