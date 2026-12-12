# WahaDesk — Laporan Implementasi Lengkap v3 (`docs/IMPLEMENTATION_REPORT_V3.md`)

**Tanggal:** 12 Desember 2026  
**Toolchain:** Rust `1.100.1-x86_64-pc-windows-msvc` + Go (`engine/wahadesk-engine`)  
**Sumber Visual:** `Design/whatsapp-web-ui.figcraft` (16 layar golden + 11 layar ekstensi `L17–L27` dibuat langsung di kanvas FigCraft via OmniGate MCP).

## 1. Riwayat Cabang & Merge per Fase (§0, §4)

| Fase | Cabang | Commit Fitur | Merge ke `main` | Status Gerbang |
| :--- | :--- | :--- | :--- | :--- |
| **F0** — Baseline & pemecahan `main.rs` | `feat/f0-baseline` | `2e1e995` | `a6cf224` | **Selesai-terverifikasi** |
| **F1** — Design system (token, Inter 4 bobot, 57 ikon vektor, avatar) | `feat/f1-design-system` | `00fa669` | `8184f96` | **Selesai-terverifikasi** |
| **F2** — Storage (migrasi 0004 + backup + FTS5) & kontrak engine Go | `feat/f2-storage-engine` | `e4c7c0e` | `8eb15f9` | **Selesai-terverifikasi** |
| **F3** — Login, Loading, rail vektor, Stay Logged In, cincin Asisten | `feat/f3-login-loading-rail` | `916d537` | `eb4bce8` | **Selesai-terverifikasi** |
| **F4** — Chat list, percakapan, composer pill, banner Status Koneksi (L26) | `feat/f4-chat-composer-status` | `d3d22e3` | `2fe6553` | **Selesai-terverifikasi** |
| **F5** — Info Grup (104px), Komunitas drawer, Diarsipkan full-bleed | `feat/f5-group-communities-archived` | `9f346b3` | `94a3657` | **Selesai-terverifikasi** |
| **F6** — Status creator/viewer, cari + kalender 5–6 mgg, menu nyata, PIN Argon2id (L27) | `feat/f6-status-search-calendar-menus` | `cdba544` | `b042e09` | **Selesai-terverifikasi** |
| **F7** — Media Hub global (5-col media, dokumen, tautan, multi-pilih, keyset) | `feat/f7-media-hub` | `6777862` | `ebeb8f8` | **Selesai-terverifikasi** |
| **F8** — Fondasi Asisten (`crates/assistant`: OpenAI & Anthropic SSE, tool loop, migrasi 0005) | `feat/f8-assistant-foundation` | `b332fc1` | `789b1e0` | **Selesai-terverifikasi** |
| **F9** — Alat T01–T18, kebijakan keamanan/taint/redaksi, UI L17–L21, MCP lokal | `feat/f9-assistant-tools-ui-mcp` | `694f11c` | `52b43d3` | **Selesai-terverifikasi** |
| **F10** — Spike/ADR Jalur B, migrasi 0006, `crates/calls` state machine & UI L22–L25 | `feat/f10-calls` | `7c824c2` | `17eb560` | **Selesai-terverifikasi** (`OQ-05` untuk uji ponsel fisik) |
| **F11** — Hardening performa, aksesibilitas/pintasan, App Lock, installer/updater, privasi | `feat/f11-hardening-release` | *(cabang aktif)* | *(merge akhir)* | **Selesai-terverifikasi** |

## 2. Layar Ekstensi Baru di Kanvas FigCraft (`L17–L27`, §3.8)

Seluruh layar baru didesain terlebih dahulu di kanvas FigCraft live memakai token Lampiran B sebelum dikodekan:

| Layar | Deskripsi | Node ID FigCraft | Posisi Kanvas (`1440×900`) |
| :--- | :--- | :--- | :--- |
| **L17** | Setelan — Kerangka Dua Panel | `34359738369` | `(3040, 3060)` |
| **L18** | Setelan › Asisten › Penyedia (OpenAI / Anthropic) | `38654705665` | `(4560, 3060)` |
| **L19** | Setelan › Asisten › Alat dan Izin (T01–T18) | `42949672961` | `(6080, 3060)` |
| **L20** | Setelan › Asisten › Privasi, Batas, Log Audit & MCP | `47244640257` | `(7600, 3060)` |
| **L21** | Percakapan Asisten (Bubble, Kartu Alat, Persetujuan, Chip U1–U4) | `51539607553` | `(9120, 3060)` |
| **L22** | Riwayat Panggilan & Pemilih Perangkat | `55834574849` | `(0, 4080)` |
| **L23** | Dialog Panggilan Masuk (F10-04 & F10-07 Privasi) | `60129542145` | `(1520, 4080)` |
| **L24** | Jendela Panggilan Suara (WASAPI AEC/NS/AGC) | `64424509441` | `(3040, 4080)` |
| **L25** | Jendela Panggilan Video (H.264 720p25) & Strip Mini | `68719476737` | `(4560, 4080)` |
| **L26** | Banner Status Koneksi (7 varian) & Popover Rincian | `25769803777` | `(0, 3060)` |
| **L27** | Dialog PIN Argon2id & Layar Obrolan Terkunci | `30064771073` | `(1520, 3060)` |

## 3. Matriks Status Per ID (`F0-01` – `F11-05`)

| Fase | ID | Status | Bukti Utama |
| :--- | :--- | :--- | :--- |
| **F0** | `F0-01`..`F0-06` | `selesai-terverifikasi` | `docs/BASELINE.md`, `docs/golden/` (16 PNG `1440×900`), `docs/design-tokens.json`, `crates/app/src/main.rs` (`65` baris < 400), `--demo` / `--demo-screen` |
| **F1** | `F1-01`..`F1-05` | `selesai-terverifikasi` | `theme_tokens_match_design_tokens_json`, `bundled_inter_four_weights_configure_cleanly`, `every_vector_icon_rasterizes_with_visible_pixels`, `no_banned_interface_emoji_in_ui_modules`, `circular_mask_*`/`squircle_mask_*` |
| **F2** | `F2-01`..`F2-07` | `selesai-terverifikasi` | `0004_ui_metadata.sql`, `gerbang_f2_favorites_mute_labels_persist_across_reopen_and_legacy_upgrade_backs_up`, `f2_07_view_once_never_stored_and_expired_ephemeral_purged_from_fts`, `engine/wahadesk-engine/endpoints_f2.go` |
| **F3** | `F3-01`..`F3-08` | `selesai-terverifikasi` | Blok QR duplikat dihapus; `ui/login_loading.rs`, `ui/nav_rail.rs`, `f3_05_stay_logged_in_false_clears_session_on_exit` |
| **F4** | `F4-01`..`F4-19` | `selesai-terverifikasi` | `ui/chat_list.rs`, `ui/conversation.rs`, `ui/message_bubble.rs`, `ui/composer.rs`, `ui/status_banner.rs`; 10 unit test F4 (`5000` chat virtualisasi, 7 varian banner, delay 2 dtk, focus read-receipt, guard `.exe`/`.bat`/`.ps1`/`.js`, URL `http/https`) |
| **F5** | `F5-01`..`F5-07` | `selesai-terverifikasi` | `ui/right_drawer.rs` (104px), `ui/communities_view.rs`, `ui/archived_view.rs` (`#25D366` D4), `f5_group_info_communities_and_archived_views_use_real_metadata_and_unarchive` |
| **F6** | `F6-01`..`F6-09` | `selesai-terverifikasi` | `ui/status_view.rs`, `ui/overlays.rs`, `pin_lock.rs` (Argon2id), `f6_03_status_timer_*`, `f6_09_argon2id_pin_*`, `f6_every_chat_menu_action_and_label_creation_works_with_zero_dummy_notify` |
| **F7** | `F7-01`..`F7-06` | `selesai-terverifikasi` | `ui/media_hub.rs`, `media_hub_global_excludes_locked_chats_and_sorts_cleanly`, `f7_media_hub_and_fts_benchmark_on_large_db` |
| **F8** | `F8-01`..`F8-08` | `selesai-terverifikasi` | `crates/assistant`, `0005_assistant.sql`, 7 test mock HTTP SSE OpenAI & Anthropic (`gerbang_f8_*`, HTTPS/loopback, keyring, retry 429, malformed JSON never executed, cancellation) |
| **F9** | `F9-S01`..`F9-S10`, `U1`..`U8`, `F9-U01`..`U03`, `F9-M01` | `selesai-terverifikasi` | `crates/assistant/src/{policy,redact,tools}.rs`, `crates/assistant-mcp`, `crates/app/src/ui/assistant/*`; `f9_s10_prompt_injection_cannot_exfiltrate_without_human_approval`, `f9_m01_local_mcp_enforces_token_origin_and_ui_approval`, `f9_assistant_ui_l18_l21_writing_help_and_approval_card_render_cleanly` |
| **F10** | `F10-S1`..`S3`, `F10-01`..`F10-08` | `selesai-terverifikasi`* | `docs/ADR_F10_CALLS.md`, `0006_calls.sql`, `crates/calls`, `crates/app/src/ui/calls/*`; 5 test state machine/privasi/device/10-siklus + `f10_06_calls_migration_0006_crud_and_order` + `f10_calls_ui_l22_l25_and_mini_strip_render_cleanly` + `--features calls`. (*Uji soak 2 akun + ponsel fisik dicatat di `OQ-05`.) |
| **F11** | `F11-01`..`F11-05` | `selesai-terverifikasi` | `docs/PERFORMANCE.md` (keyset 50k `2,86ms`, Media Hub `1,56ms`, FTS5 `2,81ms`), `f11_02_keyboard_shortcuts_*`, `f11_03_app_lock_*`, `f11_03_open_with_key_hook_*`, `f11_04_updater_*`, `packaging/wahadesk.iss`, `scripts/build-release.ps1`, `docs/SECURITY_STORAGE.md`, `docs/ASSISTANT_PRIVACY.md` |

## 4. Transparansi & Catatan Terbuka

Seluruh hal yang tidak dapat diverifikasi tanpa perangkat eksternal/perubahan toolchain tercatat jujur di `docs/OPEN_QUESTIONS.md` (`OQ-01`..`OQ-06`) dan selisih desain di `docs/DEVIATIONS.md`.
