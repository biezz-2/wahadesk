# Keamanan Penyimpanan Lokal & Enkripsi Arsip (`docs/SECURITY_STORAGE.md`)

**Terkait:** `F11-03`, `F10-S2`, `D5`, `OQ-06`.

## 1. Status Enkripsi Arsip SQLite & Analisis `libsqlite3-sys`

Audit pohon dependensi (`cargo tree -p wahadesk-storage`) bersama temuan `F10-S2` menunjukkan:

- `wahadesk-storage` memakai `sqlx-sqlite 0.8.6` yang menautkan **`libsqlite3-sys 0.30.1`** (`bundled`, tanpa ekstensi C SQLCipher).
- Cargo melarang dua versi `links = "sqlite3"` berada dalam satu binary (sehingga `whatsapp-rust-sqlite-storage` yang memakai `libsqlite3-sys 0.40.0` juga telah diisolasi lewat Jalur B di `docs/ADR_F10_CALLS.md`).
- Untuk mengaktifkan enkripsi halaman SQLCipher penuh di masa depan, hanya **satu** `libsqlite3-sys` dengan fitur `bundled-sqlcipher-vendored-openssl` yang dapat ditautkan di seluruh workspace (memerlukan OpenSSL/Perl toolchain saat kompilasi Windows).

## 2. Proteksi Aktif Saat Ini di WahaDesk (`F11-03`)

1. **Hook `PRAGMA key` Siap-SQLCipher (`Storage::open_with_key_hook`):**
   - `crates/storage` menyediakan jalur buka database yang menerima kunci master hex (diambil dari Windows Credential Manager lewat `wahadesk_waha_client::KeyringStore`, tidak pernah masuk log atau teks polos) dan memverifikasi kompatibilitas `PRAGMA cipher_version` saat driver SQLCipher aktif.
2. **Kunci Aplikasi (App Lock) Berbasis Argon2id:**
   - Pengguna dapat mengaktifkan **Kunci Aplikasi** di `Setelan > Privacy & Security` (atau pintasan `Ctrl+L` setelah PIN dibuat).
   - PIN 4–8 digit di-hash memakai **Argon2id** (`pin_lock.rs`) dengan salt acak per penyimpanan; teks polos PIN tidak pernah ditulis ke SQLite atau log.
   - Saat terkunci, seluruh jendela WahaDesk (daftar chat, isi percakapan, Asisten AI, Media Hub, panggilan) diblokir sampai PIN benar dimasukkan.
3. **Kunci Obrolan Individual (`D5` / `F4-14` / `F6-09`):**
   - Chat terkunci diblokir sebelum pesan dirender, dikecualikan secara ketat dari Media Hub global (`F7-05`), Asisten AI (`D9`), FTS lintas chat, dan dering panggilan (`F10-07`).
4. **Hardening SQLite & OS:**
   - `PRAGMA secure_delete = ON`, WAL checkpoint sebelum cadangan pra-migrasi (`.pre_v*`), izin file `0o600` pada platform Unix, serta pembersihan sesi penuh saat keluar bila *"Stay logged in"* tidak dicentang (`F3-05`).
   - Seluruh API key WAHA Remote & penyedia Asisten AI disimpan secara eksklusif di **Windows Credential Manager** (`KeyringStore`).
