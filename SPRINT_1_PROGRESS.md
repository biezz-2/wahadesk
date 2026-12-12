# Laporan Progres WahaDesk — Sprint 0 & Sprint 1 (P0)

Tanggal: 2026-12-10

## 1. Files Changed / Created

### Dokumen Audit & Keamanan (Sprint 0 + S-02)
- `BASELINE.md` — Baseline arsitektur aktual (3 mode: Embedded `whatsmeow`, Local Docker, Remote HTTPS) dan daftar perintah verifikasi.
- `PERFORMANCE_BASELINE.md` — Analisis 29 warning dari `run.log` (27 slow statement 1.006s–22.640s, 2 slow pool acquire 2.084s–2.361s).
- `KNOWN_ISSUES.md` — Verifikasi P0 (`S-01`..`S-04`, `B-01`, `B-02`) dan P1/P2 terhadap source code aktual.
- `docs/security/DATA_AT_REST_INVENTORY.md` — Inventarisasi 4 area data sensitif (`wahadesk.db`, `engine-session*.db`, `engine-cache-v2.db`, `media/`) beserta audit kompatibilitas driver (`sqlx` vs `modernc.org/sqlite`).

### Kode Sumber (Sprint 1 — P0)
- `crates/core/src/redact.rs` & `crates/core/src/lib.rs` (**S-04**): Menambahkan `SecretString` dengan `Debug`/`Display` selalu menghasilkan `[REDACTED]`.
- `crates/waha-client/src/client.rs` (**S-04**): Mengganti `api_key: String` menjadi `SecretString` dengan custom `impl Debug` yang ter-redaksi.
- `crates/waha-client/src/ws.rs` & `crates/waha-client/src/lib.rs` (**S-04**, **B-02**): Menambahkan custom `impl Debug` ter-redaksi pada `WsConfig`, counter `ws_dropped_event_count()`, dan `WsClientEvent::QueueOverflow { dropped_count }` saat antrean 1.000 penuh.
- `crates/app/src/embedded_engine.rs` & `engine/wahadesk-engine/main.go` (**S-03**, **S-04**): Menghapus pola bind-release-spawn pada parent. Child process sekarang bind langsung ke `127.0.0.1:0` dan melaporkan alamat aktual melalui `WAHADESK_ENGINE_LISTENING=http://...` di `stdout` pipe; `EmbeddedEngine` juga meredaksi `api_key` di `Debug`.
- `crates/storage/src/lib.rs` (**B-01**, **B-02**):
  - Menambahkan `process_incoming_message_tx` dan `process_message_mutation_tx` (atomik `BEGIN` -> `INSERT OR IGNORE INTO seen_events` -> `upsert_message` -> `upsert_chat_from_message_with_tx` -> `upsert_sync_cursor` -> `COMMIT`).
  - Memperbaiki `upsert_chat` dan `upsert_chat_from_message_with_tx` agar pesan masuk tidak menimpa `name` kontak dengan JID, tidak mereset `is_pinned` / `is_archived`, dan menghitung `unread_count` berdasarkan `inbound` + status chat aktif.
  - Menambahkan `mark_chat_read`.
- `crates/app/src/worker.rs` (**S-01**, **S-04**, **B-01**, **B-02**):
  - Custom `impl Debug` pada `AppCommand` yang meredaksi `api_key`.
  - Menambahkan `resolve_safe_media_path` untuk `FetchMedia`: mode Remote/non-embedded mengabaikan `X-Media-Local-Path`, memvalidasi MIME & ukuran (`<= 25 MB`), menulis bytes ke `<managed_media_dir>/downloads/<sanitized_id>.<ext>`, dan memverifikasi canonical path (`starts_with`). Embedded mode hanya boleh memakai `local_path` jika canonical path berada di bawah `managed_media_dir`.
  - Mengubah `handle_waha_ws_event` ke jalur transaksional `process_incoming_message_tx` / `process_message_mutation_tx` dan menangani `WsClientEvent::QueueOverflow` dengan `backfill_chat`.

## 2. Regression Tests yang Ditambahkan

- `crates/core/src/redact.rs`: `secret_string_redacts_debug_and_display`
- `crates/waha-client/src/client.rs`: `waha_client_debug_redacts_api_key`
- `crates/waha-client/src/ws.rs`: `ws_config_debug_redacts_api_key`
- `crates/app/src/embedded_engine.rs`: `parses_loopback_listening_announcement_only`
- `crates/storage/src/lib.rs`:
  - `incoming_message_preserves_chat_name_pin_archive_and_increments_unread`
  - `failed_transaction_does_not_mark_event_seen_allowing_retry`
- `crates/app/src/worker.rs`:
  - `remote_media_ignores_x_media_local_path_and_writes_inside_managed_dir`
  - `remote_media_rejects_executable_content_type`
  - `app_command_debug_redacts_api_key`

## 3. Status Eksekusi Test

Toolchain Rust (`cargo`) dan Go (`go`) tidak tersedia di lingkungan sandbox VM. **Eksekusi kompilasi dan test wajib dijalankan di PC lokal** sebelum melanjutkan ke Sprint 2:

```powershell
cargo fmt --all
cargo check --workspace --all-targets
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

cd engine\wahadesk-engine
gofmt -w main.go
go test ./...
go vet ./...
```

## 4. Remaining Gaps & Langkah Selanjutnya (Sprint 2 — P1)

- **S-02 (Implementasi)**: Enkripsi at-rest aktual (`SQLCipher` / `AEAD` media) belum diaktifkan di runtime karena memerlukan audit driver CGo (`wahadesk-engine`) dan `libsqlite3-sys` SQLCipher di Windows.
- **P-01**: Optimasi SQLite (`busy_timeout`, single-writer queue, batch transaction di `backfill_chat` & `list_chats`, `EXPLAIN QUERY PLAN`).
- **P-02**: Actor/worker concurrency terpisah per akun agar tidak memblokir satu loop `tokio::select!`.
- **P-03**: Melengkapi event Go engine (ack/receipt, reaction, edit, revoke, typing, group metadata).
