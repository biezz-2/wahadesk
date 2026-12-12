# WahaDesk Known Issues (Sprint 0 Audit)

Seluruh temuan berikut telah diverifikasi langsung terhadap source code aktual sebelum perbaikan Sprint 1 diterapkan.

## P0 — Keamanan & Integritas Data Kritis

1. **S-01: Kerentanan `X-Media-Local-Path` (Remote Arbitrary File Open)**
   - **Lokasi**: `crates/waha-client/src/client.rs:444-457`, `crates/app/src/worker.rs:1417-1421`, `crates/app/src/main.rs:680`.
   - **Masalah**: Header `x-media-local-path` dari respons HTTP (termasuk mode Remote) dipercaya langsung sebagai `local_path` dan dapat diteruskan ke `open::that(&local_path)`. Server remote dapat mengarahkan desktop membuka file lokal arbitrer.

2. **S-02: Data Sensitif Tanpa Enkripsi At-Rest**
   - **Lokasi**: `crates/storage/src/lib.rs:42-47`, `engine/wahadesk-engine/main.go:155-161, 332-338`.
   - **Masalah**: `wahadesk.db`, `engine-session*.db`, `engine-cache-v2.db`, dan folder `media/` disimpan plaintext. `PRAGMA secure_delete = ON` hanya menimpa halaman yang dihapus, bukan mengenkripsi database.

3. **S-03: Port Allocation Race Condition (TOCTOU) pada Embedded Engine**
   - **Lokasi**: `crates/app/src/embedded_engine.rs:24-30`.
   - **Masalah**: Parent melakukan `TcpListener::bind("127.0.0.1:0")`, membaca port, menutup listener (`drop`), lalu menjalankan `wahadesk-engine --listen 127.0.0.1:{port}`. Proses lain dapat merebut port di antara `drop` dan `spawn`.

4. **S-04: Kebocoran API Key pada `Debug` Output**
   - **Lokasi**: `crates/waha-client/src/client.rs:75-81` (`WahaClient`), `crates/waha-client/src/ws.rs:25-32` (`WsConfig`), `crates/app/src/worker.rs:28-44` (`AppCommand`), `crates/app/src/embedded_engine.rs:9-13` (`EmbeddedEngine`).
   - **Masalah**: Struct/enum tersebut menggunakan `#[derive(Debug)]` dengan `api_key: String` plaintext, sehingga berisiko tercetak di log/panic trace.

5. **B-01: Kerusakan Metadata Chat pada `upsert_chat`**
   - **Lokasi**: `crates/storage/src/lib.rs:224-251`, `crates/app/src/worker.rs:1723-1740`.
   - **Masalah**: Pesan masuk memanggil `upsert_chat` dengan `name: msg.chat_id.clone()`, `unread_count: if inbound { 1 } else { 0 }`, `is_archived: false`, `is_pinned: false`, lalu SQL `ON CONFLICT DO UPDATE` menimpa seluruh kolom tersebut—merusak nama kontak, reset unread count, dan menghapus status pin/arsip.

6. **B-02: Event Deduplication Sebelum Transaksi & Drop Queue Diam-Diam**
   - **Lokasi**: `crates/app/src/worker.rs:1710-1755`, `crates/waha-client/src/ws.rs:122-124`.
   - **Masalah**: `record_seen_event` dieksekusi di luar transaksi sebelum `upsert_message`/`upsert_chat`/`upsert_sync_cursor`. Jika penyimpanan gagal, event dianggap sudah diproses dan hilang permanen. Selain itu, `tx.try_send` di `ws.rs` membuang event baru ketika kapasitas 1.000 penuh tanpa mekanisme pemulihan/reconciliation.

## P1 & P2 — Teridentifikasi untuk Sprint Selanjutnya

- **P-01**: Slow SQLite queries hingga 22.6s (perlu single-writer queue, `busy_timeout`, batch transaction, `EXPLAIN QUERY PLAN`).
- **P-02**: Single `tokio::select!` loop di `worker.rs` memblokir command lain saat ada I/O lambat.
- **P-03**: Embedded Go engine baru mengirim event `message`, `session.status`, `history.synced` (belum ada receipt/ack, reaction event, typing, dll).
- **UI**: `crates/app/src/main.rs` 3.272 baris perlu modularisasi dan virtualized message list.
