# WahaDesk Baseline Report (Sprint 0)

Tanggal Audit: 2026-12-10
Workspace: `H:\Elkavera\wahadesk` (diaudit dari arsip `wahadesk-important.zip`)

## 1. Ringkasan Arsitektur Aktual

WahaDesk v0.2.0 adalah aplikasi desktop native berbasis **Rust (`eframe`/`egui`)** dengan **3 jalur komunikasi** yang sudah aktif di codebase:

| Mode | Implementasi | Lokasi Kode |
|---|---|---|
| **Embedded** | Go sidecar (`wahadesk-engine`) menggunakan `go.mau.fi/whatsmeow` | `engine/wahadesk-engine/main.go`, `crates/app/src/embedded_engine.rs` |
| **Local** | WAHA Docker lokal (loopback `127.0.0.1` / `[::1]`) | `deploy/local/docker-compose.yml`, `crates/waha-client/` |
| **Remote** | WAHA VPS via HTTPS + WSS | `deploy/remote/nginx-waha.conf.example`, `crates/waha-client/` |

Struktur workspace Rust (`Cargo.toml`):
- `crates/core` (`wahadesk-core`): model domain (`Account`, `Chat`, `Message`, `WahaInstance`), policy URL/session (`policy.rs`), rate limiter (`rate_limit.rs`), dan redaksi log (`redact.rs`).
- `crates/storage` (`wahadesk-storage`): SQLite cache via `sqlx` (`0.8`) + migrasi (`0001`–`0003`).
- `crates/waha-client` (`wahadesk-waha-client`): HTTP client (`reqwest 0.12`), WebSocket listener (`tokio-tungstenite 0.26`), OS Keyring (`keyring 3.6`).
- `crates/app` (`wahadesk-app`): GUI `eframe 0.31`, Tokio background worker (`worker.rs`, 1.904 baris), launcher Go sidecar (`embedded_engine.rs`), audio/voice (`voice.rs`), UI modules (`main.rs` 3.272 baris).

Dependensi Go (`engine/wahadesk-engine/go.mod`):
- `go 1.27.4`
- `go.mau.fi/whatsmeow v0.0.0-20261130232652-189ca997a8a8`
- `github.com/gorilla/websocket v1.5.3`
- `google.golang.org/protobuf v1.36.12`
- `modernc.org/sqlite v1.64.0`

## 2. Status Eksekusi Baseline Commands

> **Catatan Lingkungan Sandbox:** Lingkungan audit sandbox saat ini tidak memiliki toolchain `rustc`/`cargo` maupun `go` terpasang dan berjalan offline. Sesuai aturan verifikasi, **tidak ada klaim lulus test/build tanpa eksekusi nyata**.

Perintah baseline berikut wajib dijalankan di mesin lokal Windows (`H:\Elkavera\wahadesk`) untuk melengkapi log eksekusi:

```powershell
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

cd engine\wahadesk-engine
gofmt -d .
go test ./...
go vet ./...
```

## 3. Verifikasi Kondisi Codebase Saat Ini

- **Unit test existing yang ditemukan di source**:
  - `crates/core/src/policy.rs`: 2 test (`endpoint_policy_cases_1_to_8`, `session_name_blocks_path_traversal`)
  - `crates/core/src/redact.rs`: 1 test (`masks_phone_and_jid_without_leaking_middle_digits`)
  - `crates/storage/src/lib.rs`: 3 test (`duplicate_me_id_across_instances_is_blocked`, `replaying_1000_events_produces_no_duplicate_messages`, `search_blocks_sql_injection_and_wipe_deletes_all`)
  - `crates/waha-client/src/client.rs`: 3 test (`endpoint_policy_case_9_redirect_is_not_followed`, `oversized_response_above_5mb_is_rejected`, `list_sessions_parses_engine_object_from_live_http`)
  - `crates/waha-client/src/ws.rs`: 1 test (`spike_s3_ws_sends_header_auth_receives_event_and_reconnects`)
  - `engine/wahadesk-engine/`: belum ada file `*_test.go`.
