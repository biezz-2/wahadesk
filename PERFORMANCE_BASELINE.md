# WahaDesk Performance Baseline (Sprint 0)

Sumber: `run.log` (rekaman eksekusi `2026-12-02T12:36:50Z` – `12:57:29Z`, 29 baris warning `sqlx`).

## 1. Ringkasan Slow Query dari `run.log`

| Kategori Warning | Jumlah | Min (s) | Max (s) | Contoh Operasi |
|---|---:|---:|---:|---|
| `sqlx::query` (`slow_threshold = 1s`) | 27 | 1.006s | 22.640s | `SELECT ... FROM messages`, `INSERT INTO messages`, `INSERT INTO chats`, `INSERT OR IGNORE INTO seen_events`, `INSERT INTO sync_cursors` |
| `sqlx::pool::acquire` (`slow_acquire_threshold = 2.0s`) | 2 | 2.084s | 2.361s | Akuisisi koneksi dari pool (`max_connections = 4`) |

### Operasi Paling Lambat di `run.log`
1. **`SELECT ... FROM messages WHERE account_id = ?1 AND chat_id = ?2 ORDER BY timestamp DESC LIMIT ?3 OFFSET ?4`** — **`22.639589s`** (baris 28, `rows_returned = 20`).
2. **`INSERT OR IGNORE INTO seen_events`** — **`10.973788s`** (baris 5).
3. **`INSERT INTO sync_cursors`** — **`7.258579s`** (baris 27).
4. **`INSERT INTO messages ... ON CONFLICT DO UPDATE`** — **`5.544763s`** (baris 6).
5. **`INSERT INTO chats ... ON CONFLICT DO UPDATE`** — **`2.590383s`** (baris 7).

## 2. Akar Masalah yang Terverifikasi di Kode

1. **Banyak transaksi write kecil terpisah per event (`crates/app/src/worker.rs:1710-1748` & `backfill_chat:1826-1838`)**:
   - Setiap 1 pesan masuk membuka 4 transaksi SQLite terpisah (`record_seen_event`, `upsert_message`, `upsert_chat`, `upsert_sync_cursor`), yang masing-masing memicu fsync/WAL lock contention.
   - Pada `backfill_chat` dan `list_chats` (`worker.rs:378-380`, `899-901`, `1826-1829`), loop melakukan `upsert` satu per satu di luar transaksi batch.
2. **Pool 4 koneksi pada SQLite (`crates/storage/src/lib.rs:49-51`)**:
   - `max_connections(4)` tanpa `busy_timeout` eksplisit dan tanpa pemisahan jalur single-writer menyebabkan contention lock SQLite saat UI/worker membaca sambil menulis.
3. **Single `tokio::select!` loop (`crates/app/src/worker.rs:278`)**:
   - Seluruh command UI dan WebSocket event diproses berurutan di satu loop; query lambat 22 detik langsung membekukan pemrosesan command berikutnya.
