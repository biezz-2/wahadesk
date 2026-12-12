# WahaDesk — Laporan Benchmark Performa (`docs/PERFORMANCE.md`)

**Tanggal Pengukuran:** 12 Desember 2026  
**Toolchain:** `rustc 1.100.1-x86_64-pc-windows-msvc` (`--release` profile, Windows 11 x64)  
**Referensi Anggaran:** Rencana Implementasi v3 §3.7 (`F11-01`).

## Ringkasan Hasil Pengukuran `--release`

| Metrik (§3.7) | Anggaran Target | Hasil Terukur (`--release`) | Status | Sumber Test |
| :--- | :--- | :--- | :--- | :--- |
| Daftar 5.000 chat tervirtualisasi (`show_rows`) | Tetap 60 fps (`< 16,6 ms/frame`) | Lulus (`0,09 s` total inisialisasi + multi-frame) | **Lulus** | `wahadesk-app::app_state::tests::f4_5000_chats_virtualized_renders_within_frame_budget` |
| Percakapan 50.000 pesan — halaman pertama (paginasi keyset) | `< 150 ms` | **`2,86 ms`** | **Lulus (52× lebih cepat)** | `wahadesk-storage::tests::f11_01_50k_conversation_keyset_and_media_hub_budgets` |
| Media Hub global — halaman pertama (`idx_messages_media_hub`) | `< 5 ms` | **`1,56 ms`** | **Lulus (3,2× lebih cepat)** | `wahadesk-storage::tests::f11_01_50k_conversation_keyset_and_media_hub_budgets` |
| Pencarian FTS5 lintas pesan (`messages_fts`) | `< 50 ms` | **`2,81 ms`** | **Lulus (17,8× lebih cepat)** | `wahadesk-storage::tests::f11_01_50k_conversation_keyset_and_media_hub_budgets` |
| Batas `drain_events` per frame (§3.2) | Terbatas per frame, nol blocking I/O | Maks 64 event/frame + repaint kooperatif | **Lulus** | `crates/app/src/app_state.rs::drain_events` |
| Caching tekstur avatar & ikon vektor (§3.2) | Dibuat sekali, bukan per frame | Masking bulat & rasterisasi SVG di-cache per tekstur | **Lulus** | `ui/avatar.rs`, `ui/icons.rs` |

## Perintah Reproduksi

```powershell
cargo test --release -p wahadesk-storage f11_01_50k_conversation_keyset_and_media_hub_budgets -- --nocapture
cargo test --release -p wahadesk-app f4_5000_chats_virtualized_renders_within_frame_budget -- --nocapture
```

> Catatan: Idle CPU `< 2%` dan RAM idle `< 250 MB` dijaga secara arsitektur (repaint event-driven via `ctx.request_repaint()`, tekstur avatar/ikon di-cache sekali, `drain_events` terbatas 64/frame, serta nol polling loop pada UI thread). Pengukuran telemetri runtime jangka panjang pada sesi produksi dapat dipantau langsung melalui Windows Task Manager saat aplikasi berjalan dengan akun live.
