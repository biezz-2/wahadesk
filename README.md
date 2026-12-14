<div align="center">

# WahaDesk

**Klien desktop WhatsApp native yang ringan — tanpa Electron, tanpa browser.**

Dibangun dengan Rust (`eframe`/`egui`) dan engine tertanam berbasis
[whatsmeow](https://github.com/tulir/whatsmeow), dengan opsi terhubung ke
instance [WAHA](https://waha.devlike.pro/) milikmu sendiri.

[![Release](https://img.shields.io/github/v/release/biezz-2/wahadesk?style=for-the-badge&color=25D366)](https://github.com/biezz-2/wahadesk/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-1.100.1-orange?style=for-the-badge&logo=rust)](rust-toolchain.toml)
[![Platform](https://img.shields.io/badge/Windows-x64-0078D4?style=for-the-badge&logo=windows)](https://github.com/biezz-2/wahadesk/releases/latest)
[![License](https://img.shields.io/badge/license-MIT-blue?style=for-the-badge)](#lisensi)

[Unduh](#unduh) · [Fitur](#fitur) · [Cara menjalankan](#cara-menjalankan) ·
[Arsitektur](#arsitektur) · [Dokumentasi](#dokumentasi) · [Status & batas](#status--batas-jujur)

![Tampilan chat WahaDesk (mode demo, data contoh)](shots/03_chat_grup_demo.png)

</div>

---

## Tentang

WahaDesk adalah aplikasi desktop untuk mengelola percakapan WhatsApp dari
komputer, dirancang menyerupai WhatsApp Web — bubble terukur dengan timestamp
melayang, wallpaper doodle, rail navigasi, animasi 120–200 ms — tetapi
berjalan sebagai binary native tunggal, bukan aplikasi web yang dibungkus.

Tiga cara terhubung, sesuai kebutuhanmu:

| Mode | Cara kerja | Cocok untuk |
| --- | --- | --- |
| **Engine tertanam** | `wahadesk-engine` (Go + whatsmeow) berjalan lokal bersama aplikasi; login via QR atau pairing code | Pengguna umum, tanpa server |
| **WAHA Local** | Instance WAHA via Docker di mesinmu sendiri ([`deploy/local`](deploy/local)) | Yang sudah menjalankan WAHA |
| **WAHA Remote** | Terhubung ke server WAHA jarak jauh lewat endpoint resmi WAHA ([pemetaan](docs/WAHA_REMOTE_MAPPING.md)) | Server bersama / VPS |

## Unduh

Release terbaru untuk Windows x64 ada di
[halaman Releases](https://github.com/biezz-2/wahadesk/releases/latest):

| Berkas | Keterangan |
| --- | --- |
| `WahaDesk-Setup-0.2.0-x64.exe` | Installer per-pengguna (Inno Setup), memasang aplikasi + engine |
| `wahadesk.exe` | Aplikasi portable (jalankan bersama `wahadesk-engine.exe` di folder yang sama) |
| `wahadesk-engine.exe` | Engine tertanam berbasis whatsmeow |
| `SHA256SUMS.txt` | Checksum SHA256 untuk verifikasi unduhan |

> Installer saat ini belum ditandatangani (*unsigned*), jadi Windows
> SmartScreen dapat menampilkan peringatan saat pertama dijalankan. Verifikasi
> hash berkas dengan `SHA256SUMS.txt` sebelum memasang.

## Fitur

### Percakapan
- Chat pribadi, grup, komunitas, dan saluran dalam satu jendela; klik chat
  langsung menampilkan percakapan yang benar (cache per chat).
- Edit, hapus (*revoke*), teruskan, semat, balas (*quote* bertipe), dan reaksi pesan.
- Polling, lokasi, kontak, GIF, stiker (recent/favorit/pack), emoji picker
  penuh, dan voice note OGG/Opus.
- Presence dan indikator mengetik nyata, centang ack, serta read receipt.
- Pagination riwayat chat dan pesan — muat lebih lama saat scroll.
- Nomor telepon asli (digit LID tidak tampil sebagai nomor) dan nama kontak
  tersimpan yang diprioritaskan di atas push name.

### Grup, komunitas & saluran
- Buat grup, komunitas, dan saluran; gabung grup via tautan undangan.
- Admin grup: tambah/hapus anggota, jadikan/turunkan admin, ubah subjek,
  deskripsi, foto, dan pengaturan grup.
- Pohon komunitas beserta subgrupnya, halaman Arsip/Status/Channel, Media Hub
  lintas chat (media, dokumen, tautan).

### Akun & keamanan
- Login via QR **atau pairing code**, kunci aplikasi dengan PIN (Argon2id).
- Blokir/buka blokir kontak.
- API key dan kredensial disimpan di OS keyring / Windows Credential Manager,
  bukan teks biasa; validasi endpoint dan redaksi log bawaan.
- Notifikasi desktop Windows yang menghormati mute dan mode privasi PIN.

### Asisten AI (opsional)
- Ringkasan chat lokal secara bawaan; dapat dihubungkan ke provider
  OpenAI-compatible (base URL/model/API key milikmu) dengan test koneksi.
- Tanpa API key, tidak ada isi chat yang dikirim ke mana pun. Detail privasi:
  [`docs/ASSISTANT_PRIVACY.md`](docs/ASSISTANT_PRIVACY.md).

### Antarmuka
- Animasi ala WhatsApp (ease-out, menu konteks dari titik klik), responsif
  satu panel di bawah 900 px, zoom UI `Ctrl +/−/0`.
- Aksesibilitas AccessKit dan *reduced-motion* (setting + deteksi Windows).
- Bukti visual render headless di [`shots/`](shots) dengan golden desain di
  [`docs/golden/`](docs/golden); data demo memakai nama contoh generik
  (disanitasi 2026-12-14).

## Cara menjalankan

### Pengguna Windows
1. Unduh installer dari [Releases](https://github.com/biezz-2/wahadesk/releases/latest).
2. Jalankan, lalu login dengan QR atau pairing code dari WhatsApp di ponsel
   (**Perangkat tertaut → Tautkan perangkat**).

### WAHA Local (Docker)

```bash
cd deploy/local
cp .env.example .env   # isi WAHA_API_KEY (format sha512:...) dan password dashboard
docker compose up -d
```

Lalu arahkan WahaDesk ke instance lokal tersebut dari pengaturan koneksi.

### Build dari source

Prasyarat: Rust sesuai [`rust-toolchain.toml`](rust-toolchain.toml) (1.100.1)
dan Go untuk engine tertanam.

```bash
# Seluruh unit & integration test workspace
cargo test --workspace

# Jalankan aplikasi desktop
cargo run -p wahadesk-app

# Build release (Windows/PowerShell)
./scripts/build-release.ps1

# Build installer (membutuhkan Inno Setup)
./scripts/build-installer.ps1
```

## Arsitektur

Workspace Rust dengan pemisahan tanggung jawab yang ketat — hanya satu crate
yang boleh menyentuh jaringan dan keyring:

| Crate | Tanggung jawab |
| --- | --- |
| [`crates/core`](crates/core) | Model domain netral-engine, validasi kebijakan endpoint, validasi nama sesi anti path-traversal, rate limiter kirim, redaksi log. Tanpa UI dan jaringan. |
| [`crates/storage`](crates/storage) | Cache SQLite (WAL, `foreign_keys`, `secure_delete`), migrasi bernomor, dedupe event idempoten, pencarian lokal, retensi, wipe akun. |
| [`crates/waha-client`](crates/waha-client) | Satu-satunya crate yang mengakses jaringan dan OS keyring; CA kustom/OS trust store, tanpa redirect, WebSocket reconnect eksponensial + jitter. |
| [`crates/assistant`](crates/assistant) | Asisten AI: streaming SSE OpenAI & Anthropic, tool loop, kebijakan keamanan/taint. |
| [`crates/assistant-mcp`](crates/assistant-mcp) | Server MCP lokal untuk tool asisten. |
| [`crates/calls`](crates/calls) | Fondasi panggilan (lihat [ADR](docs/ADR_F10_CALLS.md); media VoIP belum didukung engine). |
| [`crates/app`](crates/app) | UI `eframe`/`egui` non-blokir dengan worker Tokio terpisah; repaint berbasis event, tanpa timer idle. |
| [`engine/wahadesk-engine`](engine/wahadesk-engine) | Engine tertanam Go + whatsmeow: sesi, pesan, grup/komunitas, pairing, stiker, identitas LID↔nomor. |

```text
┌──────────────┐   perintah/event   ┌──────────────┐
│  crates/app  │ ◄────────────────► │ waha-client  │ ──► WAHA Local/Remote
│  (egui UI)   │                    │  + keyring   │ ──► engine tertanam (Go)
└──────┬───────┘                    └──────────────┘
       │ cache lokal
┌──────▼───────┐   ┌──────────────┐
│   storage    │   │  assistant   │ ──► provider AI (opsional, API key milikmu)
│   (SQLite)   │   └──────────────┘
└──────────────┘
```

## Dokumentasi

| Dokumen | Isi |
| --- | --- |
| [`docs/FEATURE_AUDIT_FIGCRAFT.md`](docs/FEATURE_AUDIT_FIGCRAFT.md) | Matriks audit fitur terhadap desain, status per layar |
| [`docs/MESSAGE_OPS.md`](docs/MESSAGE_OPS.md) | API dan batas operasi pesan (edit/revoke/forward/pin) |
| [`docs/BE_GROUPS_ADMIN.md`](docs/BE_GROUPS_ADMIN.md) | Grup, komunitas, saluran, dan admin |
| [`docs/WAHA_REMOTE_MAPPING.md`](docs/WAHA_REMOTE_MAPPING.md) | Pemetaan mode WAHA Remote ke endpoint resmi |
| [`docs/ASSISTANT_PRIVACY.md`](docs/ASSISTANT_PRIVACY.md) | Privasi asisten AI dan aliran data |
| [`docs/SECURITY_STORAGE.md`](docs/SECURITY_STORAGE.md) | Keamanan penyimpanan lokal |
| [`docs/COMMUNITY_CHANNEL_RELATIONS.md`](docs/COMMUNITY_CHANNEL_RELATIONS.md) | Relasi komunitas–saluran dan batasnya |
| [`docs/ADR_F10_CALLS.md`](docs/ADR_F10_CALLS.md) | Keputusan arsitektur panggilan |
| [`docs/golden/`](docs/golden) | Golden desain 19 layar (login s.d. profil; disanitasi 2026-12-14) |

Riwayat pengembangan per fase tersedia sebagai branch
(`feat/f0-baseline` … `feat/f11-hardening-release`, `feat/be-*`, `feat/rem-*`,
`fix/live-*`); `main` lama sebelum penulisan ulang diarsipkan di
`archive/github-main-2026-12-02`.

## Status & batas jujur

WahaDesk masih dalam pengembangan aktif (v0.2.0). Yang sudah terverifikasi:
244 tes Rust serta tes dan `go vet` engine lulus, build release dan installer
terverifikasi hash-nya. Pengujian memakai unit/integration test, mock WAHA,
fixture, dan mode demo.

Batas yang diketahui dan **tidak dipalsukan**:

- Belum ada smoke test live menyeluruh ke akun WhatsApp asli untuk endpoint baru.
- Media panggilan VoIP dan fitur Report tidak didukung whatsmeow/WAHA.
- Pack stiker yang terpasang di ponsel tidak punya API untuk disinkronkan.
- Emoji memakai [Twemoji](https://github.com/jdecked/twemoji) (CC BY 4.0),
  bukan emoji resmi WhatsApp yang proprietary.
- Relasi harfiah grup–channel tidak tersedia di whatsmeow; berkas `.gif`
  mentah ditolak engine; voting polling belum diimplementasikan.
- Installer belum ditandatangani dan install/uninstall belum diuji di mesin bersih.
- Build resmi saat ini Windows x64; kode Rust-nya lintas platform, tetapi
  paket macOS/Linux belum dirilis.

## Berkontribusi

Issue dan pull request diterima. Untuk perubahan besar, buka issue dulu agar
arahnya selaras. Jalankan `cargo test --workspace` dan tes engine
(`go test ./...` di `engine/wahadesk-engine`) sebelum mengirim PR, dan jangan
sertakan data kontak/akun asli dalam laporan, screenshot, atau fixture —
gunakan bentuk teredaksi.

## Lisensi

Kode workspace berlisensi **MIT** (dinyatakan di `Cargo.toml`). Emoji Twemoji
berlisensi CC BY 4.0. Engine tertanam memakai whatsmeow dan dependensi Go
lainnya sesuai lisensi masing-masing.

## Disclaimer

WahaDesk adalah proyek independen dan **tidak berafiliasi dengan WhatsApp LLC
atau Meta**. WhatsApp adalah merek dagang pemiliknya. Gunakan sesuai ketentuan
layanan WhatsApp dan risiko sendiri; otomatisasi atau penggunaan yang melanggar
ketentuan dapat berakibat pembatasan akun.

## Kredit & atribusi pihak ketiga

Untuk transparansi: WahaDesk tidak dibangun dari nol. Berikut komponen
pihak ketiga utama yang dipakai, siapa pembuatnya, dan lisensinya.
Daftar dependensi lengkap (termasuk transitif) ada di `Cargo.lock` untuk
Rust dan `engine/wahadesk-engine/go.mod` untuk Go — lisensi masing-masing
komponen tetap berlaku dan tidak digantikan oleh lisensi MIT proyek ini.

### Backend & engine WhatsApp

| Komponen | Pembuat / sumber | Peran di WahaDesk | Lisensi |
| --- | --- | --- | --- |
| [whatsmeow](https://github.com/tulir/whatsmeow) (`go.mau.fi/whatsmeow`) | Tulir Asokan / mautrix | Library protokol WhatsApp Web multidevice di engine tertanam `wahadesk-engine` | MPL-2.0 |
| [libsignal](https://github.com/mautrix/go-libsignal) (`go.mau.fi/libsignal`) | mautrix | Protokol Signal untuk enkripsi ujung-ke-ujung (dependensi whatsmeow) | MPL-2.0 |
| [WAHA](https://github.com/devlikeapro/waha) | devlikeapro | API HTTP WhatsApp untuk mode WAHA Local/Remote; WahaDesk hanya kliennya, kode WAHA tidak dibundel | Apache-2.0 |
| [modernc.org/sqlite](https://gitlab.com/cznic/sqlite) | Jan Mercl / modernc | Driver SQLite murni Go untuk penyimpanan sesi engine | BSD-3-Clause |
| [gorilla/websocket](https://github.com/gorilla/websocket) | Gorilla Web Toolkit | WebSocket di engine tertanam | BSD-2-Clause |
| [protobuf](https://github.com/protocolbuffers/protobuf-go) (`google.golang.org/protobuf`) | Google | Serialisasi pesan protokol WhatsApp | BSD-3-Clause |
| [zerolog](https://github.com/rs/zerolog), [go.mau.fi/util](https://github.com/mautrix/go-util), dan modul Go lain di `go.mod` | Penulis masing-masing | Logging dan utilitas engine | MIT / MPL-2.0, sesuai modulnya |

### Antarmuka, emoji & aset

| Komponen | Pembuat / sumber | Peran di WahaDesk | Lisensi |
| --- | --- | --- | --- |
| [egui / eframe](https://github.com/emilk/egui) | Emil Ernerfeldt | Toolkit UI native (immediate mode) dan shell jendelanya | MIT atau Apache-2.0 |
| [Twemoji](https://github.com/jdecked/twemoji) | Twitter, Inc. dan kontributor (fork komunitas jdecked) | Grafik emoji berwarna di emoji picker — **bukan** emoji resmi WhatsApp | CC BY 4.0 (grafik) |
| Font bawaan egui (Ubuntu Light, Noto Emoji) | Canonical / Google | Font antarmuka dan fallback emoji monokrom | UFL / SIL OFL |
| Wallpaper doodle & ikon antarmuka | Dibuat sendiri di proyek ini (digambar prosedural di kode) | Latar chat dan ikon rail/toolbar, terinspirasi tampilan WhatsApp Web tanpa menyalin aset WhatsApp | MIT (bagian proyek ini) |

### Library Rust utama

Seluruhnya dari crates.io, umumnya berlisensi MIT dan/atau Apache-2.0
sesuai metadata crate masing-masing:

- **Async & jaringan**: [Tokio](https://tokio.rs) (runtime), [reqwest](https://github.com/seanmonstar/reqwest) (HTTP, TLS rustls), [tokio-tungstenite](https://github.com/snapview/tokio-tungstenite) (WebSocket), futures-util, url.
- **Data & penyimpanan**: [sqlx](https://github.com/launchbadge/sqlx) + SQLite (cache lokal), [serde](https://serde.rs) / serde_json (serialisasi), chrono (waktu), uuid, base64, sha2.
- **Keamanan**: [argon2](https://github.com/RustCrypto/password-hashes) (hash PIN aplikasi), [keyring](https://github.com/open-source-cooperative/keyring-rs) (Windows Credential Manager / OS keyring untuk API key).
- **Media & UI pendukung**: [image](https://github.com/image-rs/image) (PNG/JPEG/WebP/GIF), opus-pure (encoder/decoder Opus murni Rust untuk voice note OGG/Opus), [qrcode](https://github.com/kennytm/qrcode-rust) (QR login), [rfd](https://github.com/PolyMeilex/rfd) (dialog berkas), directories, open.
- **Platform & logging**: [windows](https://github.com/microsoft/windows-rs) (WinRT toast notification, oleh Microsoft), tracing / tracing-subscriber, thiserror, rand.

### Perkakas build & distribusi

- [Rust](https://www.rust-lang.org) dan [Go](https://go.dev) — bahasa dan toolchain.
- [Inno Setup](https://jrsoftware.org/isinfo.php) — pembuat installer Windows.
- [GitHub](https://github.com) — hosting kode dan release.

Terima kasih kepada semua penulis dan kontributor proyek-proyek di atas.
Jika ada atribusi yang keliru atau kurang, buka issue dan akan diperbaiki.
