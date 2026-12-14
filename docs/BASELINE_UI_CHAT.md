# WahaDesk — Baseline Visual UI Chat (Harness Screenshot + Diff)

Tanggal dibuat: 2026-12-12
Tujuan: mengukur kemiripan UI chat aplikasi terhadap golden FigCraft
1440×900 secara terukur (bukan klaim visual), per wilayah layar.

> Status: harness & skrip selesai ditulis, **belum dijalankan di RADS**.
> Semua angka skor di bawah masih **TBD** — jangan diisi tanpa menjalankan
> perintahnya.

---

## 1. Cara kerja harness

Flag baru (hanya aktif bersama mode demo; tanpa `--demo` flag diabaikan
dengan pesan peringatan):

| Flag / env | Arti |
| :--- | :--- |
| `--screenshot=<path.png>` / `WAHADESK_SCREENSHOT` | Render ±30 frame (min. 0,5 dtk) agar animasi & tekstur settle, minta `egui::ViewportCommand::Screenshot`, simpan PNG dari `Event::Screenshot`, lalu tutup jendela otomatis |
| `--window=1440x900` / `WAHADESK_WINDOW` | Ukuran inner jendela dalam poin logis. Saat screenshot, ukuran dikunci (min = maks, tidak bisa di-resize) |

Catatan penting:

- Ukuran PNG = poin logis × `pixels_per_point`. Agar PNG persis
  1440×900 px seperti golden, **scaling layar Windows harus 100%**
  (atau jalankan di monitor 100%). Harness mencetak ukuran PNG aktual
  ke konsol: `[wahadesk-screenshot] tersimpan: <path> (<W>x<H> px)`.
- Data demo layar 03 disamakan dengan desain FigCraft: grup **Grup Demo Komunitas**
  (terpilih, komunitas), pesan Andi Contoh (quote Rani) 19.52 → Gi 19.55 →
  banner "1 pesan belum dibaca" → Muh (quote Andi) 19.57, dan daftar
  chat sidebar: Grup Pengembang Demo, @pengguna_demo (Anda), Grup Demo Komunitas, Project
  Showcase, Komunitas Kafe Demo, Grup Demo Komunitas #2, #KomunitasKota Demo,
  Ruang Kerja Demo, Kelompok Belajar Demo. Timestamp demo deterministik (hari ini
  pukul tsb. waktu lokal) agar screenshot sebanding kapan pun dijalankan.
  Preview/waktu baris sidebar selain Grup Demo Komunitas masih asumsi — verifikasi
  terhadap `docs/ui-spec/chat-03.json` hasil ekstrak (langkah 2).
- Golden FigCraft saat ini punya cacat desain yang diketahui (bubble
  pertama 100px terpotong, wordmark/banner terpotong, font Roboto vs
  Inter di kode). Skor diff terhadap golden cacat akan mentok di bawah
  100% secara sah; perbaiki desain dulu (fase 1 rencana) sebelum
  mengejar angka.

## 2. Ekstrak spesifikasi FigCraft

```powershell
python scripts/extract_figcraft_spec.py Design/whatsapp-web-ui.figcraft
```

Menghasilkan `docs/ui-spec/chat-02.json`, `chat-03.json`, `chat-12.json`
(node id, nama, tipe, rect absolut relatif layar, teks, font, fill hex).
Root layar: 02 = id 1228 (x=1520), 03 = id 963 (x=3040),
12 = id 2377 (x=7600, y=1020), semua 1440×900. Stdlib saja.

## 3. Ambil screenshot aplikasi (mode demo)

Di root repo (RADS, Windows). Ganti `cargo run` dengan binary hasil
build bila sudah ada:

```powershell
cargo run -p wahadesk-app -- --demo-screen=02_chat_filter_grup --window=1440x900 --screenshot=shots/02_chat_filter_grup.png
cargo run -p wahadesk-app -- --demo-screen=03_chat_grup_demo    --window=1440x900 --screenshot=shots/03_chat_grup_demo.png
cargo run -p wahadesk-app -- --demo-screen=12_menu_opsi_chat  --window=1440x900 --screenshot=shots/12_menu_opsi_chat.png
```

Jendela terbuka, render sebentar, menyimpan PNG, lalu menutup sendiri.
Pastikan log konsol menunjukkan `1440x900 px`; bila lebih besar,
scaling layar bukan 100% (lihat catatan di atas).

Alternatif via env (mis. untuk skrip):

```powershell
$env:WAHADESK_DEMO = "1"
$env:WAHADESK_DEMO_SCREEN = "03_chat_grup_demo"
$env:WAHADESK_WINDOW = "1440x900"
$env:WAHADESK_SCREENSHOT = "shots/03_chat_grup_demo.png"
cargo run -p wahadesk-app
```

## 4. Diff terhadap golden

```powershell
python scripts/visual_diff.py docs/golden/02_chat_filter_grup.png shots/02_chat_filter_grup.png --json shots/02.diff.json
python scripts/visual_diff.py docs/golden/03_chat_grup_demo.png    shots/03_chat_grup_demo.png    --json shots/03.diff.json
python scripts/visual_diff.py docs/golden/12_menu_opsi_chat.png  shots/12_menu_opsi_chat.png  --json shots/12.diff.json
```

Wilayah skor (koordinat 1440×900): `rail` x 0–64, `sidebar` x 64–476,
`header` x 476–1440 y 0–64, `kanvas` x 476–1440 y 64–832,
`composer` x 476–1440 y 832–900, plus `keseluruhan`.
Metrik: `similarity%` = 100×(1 − MAE/255), `MAE`, `exact%` (piksel
identik), `within%` (selisih kanal maks ≤ toleransi, default 8).
Memakai Pillow bila ada; tanpa Pillow memakai decoder PNG stdlib
(8/16-bit non-interlaced). Ukuran kedua PNG harus sama persis,
kalau tidak skrip berhenti dengan exit code 2.

## 5. Tabel skor baseline

Isi dari keluaran `visual_diff.py` setelah langkah 3–4 dijalankan di
RADS. **TBD = belum diukur.**

### Layar 02 — filter grup (`02_chat_filter_grup`)

| Wilayah | similarity% | MAE | exact% | within% |
| :--- | ---: | ---: | ---: | ---: |
| rail | TBD | TBD | TBD | TBD |
| sidebar | TBD | TBD | TBD | TBD |
| header | TBD | TBD | TBD | TBD |
| kanvas | TBD | TBD | TBD | TBD |
| composer | TBD | TBD | TBD | TBD |
| keseluruhan | TBD | TBD | TBD | TBD |

### Layar 03 — chat Grup Demo Komunitas (`03_chat_grup_demo`)

| Wilayah | similarity% | MAE | exact% | within% |
| :--- | ---: | ---: | ---: | ---: |
| rail | TBD | TBD | TBD | TBD |
| sidebar | TBD | TBD | TBD | TBD |
| header | TBD | TBD | TBD | TBD |
| kanvas | TBD | TBD | TBD | TBD |
| composer | TBD | TBD | TBD | TBD |
| keseluruhan | TBD | TBD | TBD | TBD |

### Layar 12 — menu opsi chat (`12_menu_opsi_chat`)

| Wilayah | similarity% | MAE | exact% | within% |
| :--- | ---: | ---: | ---: | ---: |
| rail | TBD | TBD | TBD | TBD |
| sidebar | TBD | TBD | TBD | TBD |
| header | TBD | TBD | TBD | TBD |
| kanvas | TBD | TBD | TBD | TBD |
| composer | TBD | TBD | TBD | TBD |
| keseluruhan | TBD | TBD | TBD | TBD |

Catat juga saat mengisi: tanggal, commit aplikasi, commit/versi golden,
scaling layar, dan apakah golden sudah diperbaiki dari cacat bubble
terpotong.

## 6. Berkas terkait

- `crates/app/src/demo.rs` — `DemoConfig{screenshot, window}`,
  `ScreenshotHarness`, data demo layar 03.
- `crates/app/src/main.rs` — parsing flag/env, ukuran jendela, wrapper
  `HarnessApp` (tick harness setelah render; `app_state.rs` tidak diubah
  untuk harness).
- `scripts/extract_figcraft_spec.py`, `scripts/visual_diff.py`.

## Hasil pengukuran 2026-12-12 (branch feat/ui-chat-parity)

Screenshot demo release 1440×900 (hidden viewport + scheduled task
interaktif, karena sesi SSH non-interaktif tidak merender GUI), dibandingkan
ke golden FigCraft terkoreksi dengan `scripts/visual_diff.py`:

| Layar | Keseluruhan | Rail | Sidebar | Header | Kanvas | Composer |
|---|---|---|---|---|---|---|
| 02 filter grup | 96,25% | 98,12% | 93,54% | 97,20% | 97,17% | 98,69% |
| 03 Grup Demo Komunitas | 96,13% | 98,12% | 93,00% | 97,20% | 97,22% | 98,69% |
| 12 menu opsi | 94,47% | 98,12% | 92,85% | 96,61% | 94,60% | 96,84% |

Selisih terbesar di sidebar: data demo (waktu/preview/avatar inisial) belum
identik 1:1 dengan golden dan ada chip "Daftar" ekstra WahaDesk.

## Bukti visual headless 2026-12-13 (branch feat/rem-screenshot)

### Akar hang harness lama

Harness lama bergantung pada `eframe::run_native` + viewport tersembunyi
(`with_visible(false)`) + `ViewportCommand::Screenshot`, dan timeout-nya
dihitung dalam frame (600 frame). Di sesi SSH non-interaktif Windows tidak
ada desktop interaktif yang merender jendela itu, sehingga frame event-loop
bisa berhenti total: settle 30 frame tidak tercapai dan timeout berbasis
frame tidak pernah terpicu — proses menggantung tanpa batas waktu dinding.
Workaround lama adalah scheduled task interaktif.

### Solusi: screenshot demo headless (bawaan)

`--screenshot` demo sekarang dirutekan ke jalur headless
(`crates/app/src/headless_screenshot.rs`), tanpa membuat jendela/display:

1. `egui::Context::run` 31 frame dengan waktu sintetis deterministik
   (langkah 1/30 dtk sampai 1,0 dtk) pada ukuran `--window` (bawaan
   1440x900), data demo sintetis saja.
2. `Context::tessellate` frame terakhir menjadi mesh segitiga.
3. Rasterisasi CPU perangkat lunak termasuk tekstur font/gambar dari
   `textures_delta` (bilinear, wrap clamp/repeat/mirror, blending
   premultiplied), supersampling 2x lalu box-downsample.
4. Simpan PNG (kompresi terbaik + filter adaptif), verifikasi magic PNG,
   lalu keluar. Ada deadline waktu dinding 60 dtk (dapat diubah lewat
   `WAHADESK_SCREENSHOT_TIMEOUT_SECS`, 1-600); lewat deadline proses
   error dan keluar dengan exit code 1, tidak menggantung.

Jalur jendela/GPU lama tetap tersedia untuk desktop interaktif lewat
`--screenshot-window` atau `WAHADESK_SCREENSHOT_WINDOW=1`.
Layar demo baru: `--demo-screen=channels` (tab Saluran; belum ada golden).

Perintah (binary debug di worktree; release sama saja):

```powershell
target\debug\wahadesk.exe --demo-screen=02_chat_filter_grup --window=1440x900 --screenshot=shots/02_chat_filter_grup.png
target\debug\wahadesk.exe --demo-screen=03_chat_grup_demo    --window=1440x900 --screenshot=shots/03_chat_grup_demo.png
target\debug\wahadesk.exe --demo-screen=12_menu_opsi_chat  --window=1440x900 --screenshot=shots/12_menu_opsi_chat.png
target\debug\wahadesk.exe --demo-screen=08_status_daftar   --window=1440x900 --screenshot=shots/08_status_daftar.png
target\debug\wahadesk.exe --demo-screen=channels           --window=1440x900 --screenshot=shots/channels.png
python scripts/visual_diff.py docs/golden/03_chat_grup_demo.png shots/03_chat_grup_demo.png --json shots/03_chat_grup_demo.diff.json
```

Di sesi SSH RADS tiap layar selesai ±10,3 dtk (build debug; render ±8,6 dtk)
dengan exit code 0 dan log `[wahadesk-screenshot] tersimpan (headless): ...`.

### Hasil diff lawan golden (2026-12-13, headless CPU)

PNG bukti di-commit di `shots/` (1440x900 semua; total 5 PNG ±886 KB)
beserta `*.diff.json` per layar bergolden.

| Layar | PNG (byte) | Keseluruhan | Rail | Sidebar | Header | Kanvas | Composer |
|---|---:|---:|---:|---:|---:|---:|---:|
| 02 filter grup | 204.329 | 96,33% | 96,76% | 94,15% | 96,14% | 97,18% | 98,78% |
| 03 Grup Demo Komunitas | 224.936 | 96,21% | 96,76% | 93,75% | 96,13% | 97,18% | 98,78% |
| 12 menu opsi | 247.146 | 94,49% | 96,76% | 93,75% | 95,55% | 94,37% | 96,93% |
| 08 status | 66.739 | 98,45% | 97,16% | 97,19% | 99,54% | 98,96% | 100,00% |
| channels | 142.502 | — (belum ada golden) | | | | | |

Angka keseluruhan 02/03/12 sebanding pengukuran GPU 2026-12-12
(96,25% / 96,13% / 94,47%), jadi rasterisasi CPU setia terhadap jalur GPU.
Selisih terbesar tetap sidebar (data demo waktu/preview/avatar belum 1:1
dengan golden) dan kanvas 12 (overlay menu opsi). Wilayah composer 08
100% karena wilayah itu latar polos yang sama di kedua gambar, bukan
bukti composer status.

Batas jujur: blending headless di ruang sRGB (GPU egui_glow dapat blending
di ruang linear), sampling tekstur bilinear tanpa mipmap (diredam
supersampling 2x), dan primitif paint-callback GPU tidak dapat dirender
headless — bila muncul, proses error jelas dan menyarankan
`--screenshot-window`. Aplikasi saat ini tidak memakai paint callback.
