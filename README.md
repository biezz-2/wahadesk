# WahaDesk v0.2

Klien desktop lintas platform (Windows, macOS, Linux) berbasis Rust native untuk instance [WAHA](https://waha.devlike.pro/) (Local maupun Remote), dibangun mengikuti **PRD WahaDesk v0.2**.

## Arsitektur Workspace (ADR-09)

- `crates/core` (`wahadesk-core`): Model domain netral-engine, validasi kebijakan endpoint (FR-002, 9 kasus uji), validasi nama sesi anti path-traversal (A9), rate limiter kirim 10 pesan/menit per akun (FR-023), dan redaksi log (NFR-07). Tanpa dependensi UI maupun jaringan.
- `crates/storage` (`wahadesk-storage`): Cache SQLite dengan `WAL`, `foreign_keys`, `secure_delete`, migrasi bernomor, blokir duplikasi `me_id` lintas instance (FR-010), dedupe event idempoten (FR-009), pencarian lokal berparameter (FR-013), retensi 30 hari, dan wipe akun penuh (FR-017).
- `crates/waha-client` (`wahadesk-waha-client`): Satu-satunya crate yang mengakses jaringan dan OS Keyring (`apple-native`, `windows-native`, `sync-secret-service` + `crypto-rust` — A1). Mendukung CA kustom / OS trust store (ADR-08), tanpa redirect (FR-002), batas 4 request paralel dan 5 MB response JSON (NFR-06, A6), parsing `engine` objek (A2), serta WebSocket reconnect eksponensial + jitter 1–60 detik (FR-009).
- `crates/app` (`wahadesk-app`): UI `eframe`/`egui` non-blokir dengan worker Tokio terpisah (A4) dan repaint berbasis event tanpa timer idle (A10, NFR-02).

## Menjalankan & Menguji

```bash
# Jalankan seluruh unit & integration test workspace
cargo test --workspace

# Jalankan aplikasi desktop
cargo run -p wahadesk-app
```

## Menjalankan WAHA Local (FR-019)

```bash
cd deploy/local
cp .env.example .env
# Isi WAHA_API_KEY (format sha512:...) serta password Dashboard & Swagger
docker compose up -d
```
