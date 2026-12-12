# Rencana Pelaksanaan Fase F0 — Baseline & Persiapan

Tanggal: 2026-12-12
Cabang: `feat/f0-baseline` (berangkat dari commit baseline `main`)
Referensi: `WahaDesk — Rencana Implementasi Lengkap v3` (§0, §2, §4 F0, §5, Lampiran E)

## 1. Tujuan & Daftar Butir F0

| ID | Deskripsi | Target Output |
| :--- | :--- | :--- |
| `F0-01` | Jalankan seluruh perintah verifikasi §5 sebelum perubahan kode dan catat hasilnya | `docs/BASELINE.md` |
| `F0-02` | Verifikasi angka audit §2 dan skema SQLite saat ini (`0001`–`0003`) | Tercatat di `docs/BASELINE.md` |
| `F0-03` | Ekspor golden screenshot 16 layar (`1440×900`) dan design tokens + vektor dari `Design/whatsapp-web-ui.figcraft` | `docs/golden/01_*.png`..`16_*.png`, `docs/design-tokens.json` |
| `F0-04` | Pecah `crates/app/src/main.rs` (3.370 baris) ke modul-modul `crates/app/src/ui/` tanpa mengubah perilaku | `main.rs < 400` baris; semua test hijau |
| `F0-05` | Tambahkan mode demo dengan data sintetis (`--demo` / `WAHADESK_DEMO=1`) agar UI bisa diuji & difoto tanpa akun WhatsApp | `crates/app/src/demo.rs` + unit test |
| `F0-06` | Catat versi Rust (`>= 1.95` untuk `whatsapp-rust 0.8`) dan pustaka SQLite yang dipakai storage & engine | Tercatat di `docs/BASELINE.md` |

## 2. Daftar Asumsi F0

1. **Inisialisasi Git lokal:** Direktori workspace sebelumnya belum merupakan repositori Git (`fatal: not a git repository`). Kami menginisialisasi repo Git di root workspace, membuat commit awal `main` sebagai snapshot pra-F0, lalu bekerja pada cabang `feat/f0-baseline` sesuai aturan §0 ("Satu fase = satu cabang = satu PR").
2. **Toolchain Windows (GNU + MinGW):** Mesin lokal ini tidak memiliki Visual Studio Build Tools (`link.exe`), sehingga build & test Rust dijalankan dengan `+stable-x86_64-pc-windows-gnu` (`rustc 1.100.1`, memenuhi syarat `>= 1.95`) dan `D:\mingw64\bin` di `PATH` (WinLibs GCC 16.2.0). Target MSVC tetap didukung tanpa perubahan kode.
3. **Ekspor Golden Screenshot (`F0-03`):** Tool `run_command` / `file.exportLayers` pada FigCraft MCP tidak aktif/diizinkan pada token OmniGate saat ini. Namun file lokal `Design/whatsapp-web-ui.figcraft` telah diverifikasi identik dengan sesi live FigCraft MCP (`document: "whatsapp-web-ui"`, `cx=5280.0, cy=1470.0`). Oleh karena itu, 16 golden PNG `1440×900` dirender deterministik langsung dari `document.json` (SVG → headless Edge) dan dicatat transparan di `docs/OPEN_QUESTIONS.md`.
4. **Refaktor tanpa perubahan perilaku (`F0-04`):** Pemecahan `main.rs` di F0 **tidak** mengubah desain visual, tidak menghapus blok fungsional apa pun (blok duplikat QR akan dihapus di `F3-01`), dan tidak menambah migrasi DB (migrasi `0004` masuk F2). Struktur modul dibuat siap pakai untuk F1–F7 (`app_state.rs`, `helpers.rs`, `ui/chat_list.rs`, `ui/conversation.rs`, `ui/settings_view.rs`).
5. **Keamanan mode demo (`F0-05`):** Mode demo (`--demo` atau `WAHADESK_DEMO=1`) tidak pernah menyentuh OS Keyring, tidak membuka koneksi WAHA/WhatsApp, tidak memicu `wahadesk-engine`, tidak memakai nomor telepon nyata (hanya nomor uji sintetis `+62 800-0000-00XX`), dan menggunakan data sintetis di memori semata.

## 3. Kriteria Gerbang F0

- Perilaku aplikasi identik dengan snapshot pra-F0 (plus mode `--demo` opt-in).
- `crates/app/src/main.rs` `< 400` baris.
- Seluruh perintah §5 (`cargo fmt --check`, `cargo check`, `cargo test`, `cargo clippy -- -D warnings`, `gofmt -l`, `go test`, `go vet`, `go build`) lulus dengan exit code `0`.
- 16 golden PNG di `docs/golden/` dan `docs/design-tokens.json` terverifikasi ada & valid.
