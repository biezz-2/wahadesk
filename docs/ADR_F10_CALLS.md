# ADR F10 — Arsitektur Mesin Panggilan Suara & Video (`docs/ADR_F10_CALLS.md`)

**Status:** Diterima (Fase F10-S — 12 Desember 2026)  
**Terkait:** Keputusan `D3`, `D8`, `F10-S1..S3`, `F10-01..F10-08`, Lampiran D.

## 1. Konteks & Hasil Spike Teknis (`F10-S2`)

Audit dependensi dan kompatibilitas build dijalankan langsung terhadap crates.io dan pohon dependensi workspace saat ini (`rustc 1.100.1-x86_64-pc-windows-msvc`):

| Pemeriksaan | Temuan Terverifikasi | Implikasi |
| :--- | :--- | :--- |
| **Versi Rust (MSRV)** | `rustc 1.100.1` terpasang vs MSRV `whatsapp-rust 0.8.0` = `1.95` | **Lulus** — compiler MSVC memenuhi syarat MSRV. |
| **Lisensi** | `whatsapp-rust 0.8.0`: `MIT`; `ZapFast` referensi: `MIT` | **Kompatibel** dengan lisensi MIT WahaDesk. |
| **Fitur VoIP `whatsapp-rust 0.8.0`** | Fitur `voip = [voip-mlow, voip-libopus, voip-relay-native]` memakai `opus@0.4`, `rtc-dtls/sctp/datachannel@=0.21.1`, `wacore@0.8.0` | Tersedia resmi di crates.io `0.8.0` (masih pra-1.0). |
| **Konflik `libsqlite3-sys`** | `wahadesk-storage` (`sqlx-sqlite 0.8.6`) menautkan `libsqlite3-sys 0.30.1`. Fitur default `whatsapp-rust` mengaktifkan `whatsapp-rust-sqlite-storage 0.8.0` (`diesel 2.4.0`) yang menautkan **`libsqlite3-sys 0.40.0`**. | **KONFLIK LINK TERDETEKSI** jika default features diaktifkan dalam satu proses! Cargo menolak dua versi `links = "sqlite3"` dalam satu binary. |
| **Solusi Konflik SQLite** | (1) Menonaktifkan default features (`default-features = false, features = ["voip", "tokio-transport", "tokio-runtime", "ureq-client", "tokio-native"]`) dan memakai store sesi ringan / adapter `wahadesk-storage`, ATAU (2) menjalankan transport `whatsapp-rust` VoIP pada helper sidecar terisolasi (Jalur B) dengan Cargo feature `calls` opsional. | **Nol konflik `libsqlite3-sys`**, build default tetap ringan & cepat. |

## 2. Perbandingan Opsi Jalur (`F10-S3`)

| Jalur | Ringkasan | Kelebihan | Kekurangan / Risiko |
| :--- | :--- | :--- | :--- |
| **A — Migrasi Penuh ke `whatsapp-rust`** | Mengganti seluruh `engine/wahadesk-engine` (Go/whatsmeow) dengan `whatsapp-rust` dalam satu proses Rust. | Satu proses, tanpa sidecar Go, tidak butuh QR kedua. | Kerja parity sangat besar (sync history, communities, app-state, status, media), wajib tautkan ulang semua akun, dan berisiko konflik `libsqlite3-sys` jika memakai `whatsapp-rust-sqlite-storage`. |
| **B — Engine Go Tetap + `whatsapp-rust` Khusus Panggilan (DIPILIH)** | Mempertahankan `wahadesk-engine` (Go) untuk pesan/komunitas/status; `crates/calls` membungkus state machine, pipeline audio/video, dan `CallBackend` yang terhubung ke perangkat tertaut kedua `whatsapp-rust` di balik Cargo feature `calls` dan runtime `FeatureFlags::calls_audio/calls_video`. | Paling aman dan cepat untuk rilis v1; tidak merusak stabilitas chat Go; nol konflik `libsqlite3-sys`; jika tidak aktif atau gagal capability, tombol panggilan otomatis fallback menjadi shortcut Media Hub (`D3`). | Memerlukan satu slot perangkat tertaut tambahan (QR kedua saat mengaktifkan panggilan) dan dua klien tidak resmi pada akun yang sama. |
| **C — `meowcaller` di Engine Go** | Integrasi `meowcaller` langsung di sidecar Go. | Satu sesi whatsmeow. | Bergantung fork `whatsmeow` non-upstream dan terdapat laporan kegagalan audio masuk (Lampiran D). Ditetapkan sebagai cadangan terakhir saja. |

## 3. Keputusan Final

1. **Memilih Jalur B** untuk rilis v1 WahaDesk, dengan **Jalur A** dicatat sebagai proyek migrasi terpisah pasca-v1 apabila `whatsapp-rust` mencapai stabilitas 1.0 dan parity penuh.
2. Seluruh state machine panggilan, kontrak `CallBackend`, manajemen perangkat (WASAPI + Media Foundation), dan kebijakan privasi (`F10-01`..`F10-08`) diimplementasikan di crate tersendiri `crates/calls` (`wahadesk-calls`), diisolasi di balik Cargo feature `calls` (§3.6) dan runtime flags `FeatureFlags::{calls_audio, calls_video, calls_group}` (semuanya **OFF** secara default).
3. Mode **WAHA Remote** selalu memaksa `supports_any_calls() == false` (panggilan dinonaktifkan; tombol header tetap menjadi shortcut Media Hub dengan tooltip).
4. Uji soak live 10 menit / 10 siklus terhadap ponsel fisik (`F10-S1`) dan matriks dua akun fisik (`Gerbang F10`) dicatat secara transparan di `docs/OPEN_QUESTIONS.md` (`OQ-05`) karena memerlukan perangkat ponsel & nomor uji WhatsApp fisik di luar lingkungan CI otomatis; seluruh logika sensitif (state machine, privasi chat senyap/arsip/terkunci, fallback kamera gagal, fallback perangkat dicabut, batas 1 panggilan aktif, dan UI L22–L25) diverifikasi 100% lewat unit test otomatis sebelum UI.
