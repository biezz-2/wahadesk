# WahaDesk — Baseline Report (Fase F0)

Tanggal: 2026-12-12
Cabang: `feat/f0-baseline` (berangkat dari commit baseline `main` `a221b54`)
Lingkungan: Windows (`x86_64`), toolchain Rust GNU + WinLibs MinGW-w64 (`D:\mingw64\bin`), Go `1.27.4`

---

## 1. Versi Toolchain & Pustaka SQLite (`F0-06`)

| Komponen | Versi Terverifikasi | Catatan |
| :--- | :--- | :--- |
| **Rust (`rustc`)** | `rustc 1.100.1 (20ddd0171 2026-11-25)` (`rust-toolchain.toml`: `channel = "1.100.1"`) | Memenuhi syarat minimum `whatsapp-rust 0.8` (`>= 1.95`). |
| **Cargo** | `cargo 1.100.1 (3acc79c0c 2026-11-05)` | Komponen aktif: `rustfmt`, `clippy`. Target aktif di mesin lokal: `stable-x86_64-pc-windows-gnu` (lihat `OQ-02`). |
| **Go** | `go1.27.4 windows/amd64` | Engine sidecar: `go.mau.fi/whatsmeow v0.0.0-20261130232652-189ca997a8a8`. |
| **UI Framework** | `eframe 0.31.1`, `egui 0.31.1` | — |
| **SQLite (Rust `crates/storage`)** | `sqlx 0.8.6` → `sqlx-sqlite 0.8.6` → `libsqlite3-sys 0.30.1` | **Tidak ada `rusqlite`** di `Cargo.lock` saat ini. Penting untuk konflik `libsqlite3-sys` saat spike `F10-S2` & enkripsi `F11-03`. |
| **SQLite (Go `engine/wahadesk-engine`)** | `modernc.org/sqlite v1.64.0` (pure-Go via `modernc.org/libc v1.80.1`) | Tanpa CGo; terpisah dari proses Rust. |

---

## 2. Hasil Eksekusi Perintah Baseline §5 (`F0-01`)

Seluruh perintah dijalankan pada snapshot pra-F0 (`a221b54`) sebelum perubahan kode apa pun:

| Perintah | Exit Code | Ringkasan Output |
| :--- | :---: | :--- |
| `cargo +stable-x86_64-pc-windows-gnu fmt --all -- --check` | `0` | Bersih tanpa diff format |
| `cargo +stable-x86_64-pc-windows-gnu check --workspace --all-targets` | `0` | `Finished dev profile [unoptimized + debuginfo] target(s) in 23.17s` |
| `cargo +stable-x86_64-pc-windows-gnu test --workspace` | `0` | **21 passed, 0 failed** (`wahadesk-app`: 4, `wahadesk-core`: 5, `wahadesk-storage`: 5, `wahadesk-waha-client`: 7; doc-tests: 0) |
| `cargo +stable-x86_64-pc-windows-gnu clippy --workspace --all-targets -- -D warnings` | `0` | `Finished dev profile` — 0 warnings, 0 errors |
| `cd engine\wahadesk-engine; gofmt -l .` | `0` | Keluaran kosong (semua file terformat) |
| `cd engine\wahadesk-engine; go test ./...` | `0` | `? wahadesk-engine [no test files]` |
| `cd engine\wahadesk-engine; go vet ./...` | `0` | Bersih tanpa issue |
| `cd engine\wahadesk-engine; go build -o ..\..\target\debug\wahadesk-engine.exe .` | `0` | Binary engine berhasil di-build |

---

## 3. Verifikasi Audit §2 & Skema SQLite Saat Ini (`F0-02`)

### A. Verifikasi Metrik Codebase & Desain

| Item Audit §2 | Klaim di Dokumen v3 | Hasil Verifikasi Aktual | Status |
| :--- | :--- | :--- | :---: |
| `crates/app/src/main.rs` (pra-F0) | `3.370` baris | `3.370` baris | Cocok |
| `render_chats_view` (pra-F0) | `1.570` baris | Baris `1323–2892` = `1.570` baris | Cocok |
| Duplikat layar QR di `main.rs` | `main.rs:1885–2060` | Baris `1885–2060` (`if let Some(tex) = self.qr_texture.clone()`) | Cocok |
| `Design/whatsapp-web-ui.figcraft` | 16 layar `1440×900`, `3.442` node, `16` ikon vektor | 16 frame `1440×900`, `3.442` node, `16` vector entries, pusat `(5280.0, 1470.0)` (identik dengan sesi live FigCraft MCP) | Cocok |
| `crates/app/src/theme.rs` | Sebagian warna | `89` baris; belum mencakup token baru di Lampiran B v3 | Cocok |
| `crates/app/src/ui/*` | 7 file (`login_loading`, `media_hub`, `media_viewer`, `mod`, `nav_rail`, `overlays`, `right_drawer`, `status_view`) | 8 file termasuk `mod.rs` (total ~3.000 baris) | Cocok |

### B. Skema SQLite Saat Ini (`crates/storage/migrations/`)

1. **`0001_initial_schema.sql`**:
   - Tabel: `waha_instances`, `accounts` (unique index `idx_accounts_unique_me_id`), `chats` (`idx_chats_account_last_ts`), `messages` (`idx_messages_account_chat_ts`), `sync_cursors`, `seen_events` (`idx_seen_events_seen_at`), `app_settings`, `security_events`.
2. **`0002_chat_flags.sql`**:
   - `chats`: tambah `is_archived`, `is_pinned`, `is_channel`.
3. **`0003_message_sender_quote.sql`**:
   - `messages`: tambah `sender_jid`, `sender_name`, `sender_phone`, `quoted_id`, `quoted_sender`, `quoted_body`, `reaction`.
   - *(Catatan: kolom `ack` dan `quoted_id` sudah ada pada skema saat ini — `ack` di `0001`, `quoted_id` di `0003` — sehingga migrasi `0004_ui_metadata` di F2 tidak perlu menduplikasi `ALTER TABLE` untuk kedua kolom tersebut.)*

---

## 4. Golden Screenshots & Design Tokens (`F0-03`)

- Design tokens + 16 definisi layar + 16 path SVG vektor diekspor ke `docs/design-tokens.json` (`20.646` bytes).
- 16 golden screenshots (`1440×900` PNG) diekspor ke `docs/golden/01_login.png` s.d. `docs/golden/16_media_hub_tautan.png` (lihat catatan `OQ-01` di `docs/OPEN_QUESTIONS.md`).
- Golden tambahan 17-22 (Saluran, Panggilan, Asisten, Setelan, Profil, Chat baru; 1440x900) dibuat 2026-12-13 di dokumen FigCraft terpisah `whatsapp-web-ui-golden-tambahan` (dokumen live `whatsapp-web-ui` yang dirty tidak disentuh/disimpan) dan diekspor ke `docs/golden/17_saluran.png` s.d. `docs/golden/22_chat_baru.png`. Data contoh saat itu ternyata sama dengan isi WhatsApp pemilik (lihat catatan sanitasi di bawah); rail mengikuti urutan app terkini (Chat-Panggilan-Status-Saluran-Komunitas-Asisten), bukan urutan rail lama di dokumen asal.

---

## 5. Hasil Refactor Modular, Mode Demo & Gerbang F0 (`F0-04`, `F0-05`)

### A. Pemecahan `crates/app/src/main.rs` (`F0-04`)

`crates/app/src/main.rs` berkurang dari **3.370 baris** menjadi **90 baris** (`< 400` baris sesuai syarat Gerbang F0) tanpa mengubah perilaku mode live:

| File | Jumlah Baris | Tanggung Jawab |
| :--- | :---: | :--- |
| `crates/app/src/main.rs` | `90` | Bootstrap aplikasi, parsing argumen `--demo` / `--demo-screen`, konfigurasi font & `eframe::run_native` |
| `crates/app/src/app_state.rs` | `1.374` | `WahaDeskApp`, `AppRuntime` (`Live`/`Demo`), `drain_events`, `render_ui`, `impl eframe::App` |
| `crates/app/src/demo.rs` | `881` | Dataset sintetis 100% lokal (nomor uji `+62 800-0000-xxxx`), `DemoStore`, 17 preset layar & unit tests |
| `crates/app/src/ui/helpers.rs` | `128` | Helper avatar, QR texture, format waktu, truncasi preview, alias warna kompatibilitas |
| `crates/app/src/ui/chat_list.rs` | `559` | Sidebar daftar chat (Kolom 2) |
| `crates/app/src/ui/conversation.rs` | `1.058` | Panel percakapan, bubble, sticker drawer, composer (Kolom 3) |
| `crates/app/src/ui/settings_view.rs` | `471` | Tampilan Setelan dua panel |

### B. Mode Demo Sintetis (`F0-05`)

- Aktivasi: `wahadesk.exe --demo` atau `WAHADESK_DEMO=1`
- Lompat langsung ke layar tertentu untuk pengujian & screenshot: `--demo-screen <nama>` atau `WAHADESK_DEMO_SCREEN=<nama>` (mendukung seluruh 16 layar desain `01_login`..`16_media_hub_tautan` plus `settings`).
- Tidak membuka SQLite, OS Keyring, maupun engine Go; seluruh aksi kirim/reaksi/pencarian berjalan in-memory.

### C. Verifikasi Gerbang F0 (§5 Pasca-Refactor)

| Perintah | Exit Code | Ringkasan Output |
| :--- | :---: | :--- |
| `cargo +stable-x86_64-pc-windows-gnu fmt --all -- --check` | `0` | Bersih tanpa diff |
| `cargo +stable-x86_64-pc-windows-gnu check --workspace --all-targets` | `0` | `Finished dev profile` (`1.72s`) |
| `cargo +stable-x86_64-pc-windows-gnu test --workspace` | `0` | **28 passed, 0 failed** (`wahadesk-app`: 11 termasuk uji render headless 17 layar demo, `wahadesk-core`: 5, `wahadesk-storage`: 5, `wahadesk-waha-client`: 7) |
| `cargo +stable-x86_64-pc-windows-gnu clippy --workspace --all-targets -- -D warnings` | `0` | `0` warnings, `0` errors |
| `cd engine\wahadesk-engine; gofmt -l .` | `0` | Bersih |
| `cd engine\wahadesk-engine; go test ./...` | `0` | `? wahadesk-engine [no test files]` |
| `cd engine\wahadesk-engine; go vet ./...` | `0` | Bersih |
| `cd engine\wahadesk-engine; go build -o ..\..\target\debug\wahadesk-engine.exe .` | `0` | Binary engine berhasil di-build |

- Catatan sanitasi 2026-12-14: nama grup/orang pada data demo lama ternyata sama dengan isi WhatsApp pemilik, bukan fiktif. Seluruh nama demo diganti nama contoh generik (mis. Grup Demo Komunitas, Andi Contoh, @pengguna_demo) di kode demo, dokumen, spesifikasi UI, dan dokumen FigCraft; screenshot `shots/` dan golden layar 02-04, 06-16 dirender ulang dari data demo tersanitasi, dan golden 18/19/22 yang memuat nama lama dihapus. Angka kemiripan visual sebelum tanggal ini adalah catatan historis terhadap golden lama.
