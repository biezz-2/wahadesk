# Audit Fitur FigCraft WahaDesk — Matriks Final Build 2026-12-13

Matriks final untuk build hasil integrasi branch
`feat/integrate-remaining-backend` (di atas `main` @ `ca75460`) di RADS.
Dokumen ini menggantikan seluruh baris matriks lama yang kedaluwarsa:
fitur yang dulu tertulis "belum ada / jujur nonaktif" untuk pairing code,
paginasi riwayat, edit/hapus/teruskan/semat pesan, polling/lokasi/kontak/
GIF, blokir, buat grup/komunitas/saluran, admin grup, provider AI, dan
notifikasi desktop kini terimplementasi. Metode: telusur handler tiap
elemen interaktif sampai efek nyata (state/perintah worker/engine),
perbaikan per wilayah, verifikasi test dan screenshot demo headless.
Backend nyata adalah engine Go tertanam berbasis whatsmeow (meniru
sebagian path WAHA + endpoint kustom), atau WAHA Remote resmi lewat
adapter endpoint resmi (lihat `docs/WAHA_REMOTE_MAPPING.md`).

Status:

- **Berfungsi** = terbukti handler sampai efek pada jalur yang diuji.
- **Berfungsi (mock/unit-verified, belum live)** = implementasi lengkap
  dan lulus unit/mock test, tetapi belum smoke-test dengan akun asli.
  Semua fitur backend baru pada build ini berstatus ini; tidak ada aksi
  live akun asli selama finalisasi.
- **Sebagian** = jalan dengan batasan yang dinyatakan.
- **Jujur nonaktif** = tidak ada dukungan backend/protokol; UI menyatakan
  alasannya dan tidak memalsukan keberhasilan.
- **Belum ada** = tidak ada UI/backend.

Verifikasi build ini sebelum finalisasi docs: `cargo test --workspace`
244 lulus, `go test` + `go vet` engine OK. Screenshot demo headless dan
diff visual terhadap golden ada di `shots/*.png` + `shots/*.diff.json`
(data demo saja, bukan akun asli).

## Matriks per layar (22 golden)

| Layar | Berfungsi | Sebagian / batasan | Jujur nonaktif / belum ada |
|---|---|---|---|
| 01 Login | QR tampil, segarkan QR (sesi yang tampil), auto-refresh QR 25 dtk, bantuan FAQ, kembali ke Chat, tetap masuk (dipersist). Tab kode pairing: nomor internasional, salin kode, kedaluwarsa/refresh, galat jujur — berfungsi (mock/unit-verified, belum live); embedded whatsmeow `PairPhone`, WAHA Remote endpoint resmi `auth/request-code` | Login sesi non-default/remote tidak otomatis; multi-akun QR | Belum diuji pairing akun asli |
| 02 Chat filter grup | Rail Chat/Panggilan/Status/Saluran/Komunitas/Asisten/Setelan/Media, badge unread, pencarian chat, chip Semua/Belum dibaca/Favorit/Grup/Daftar, baris Diarsipkan selalu tampil, klik baris langsung membuka chat (cache per chat, tanpa bubble basi), chevron/klik-kanan menu tanpa membuka chat, menu sidebar, chat baru, ganti akun, buat grup (mock/unit-verified, belum live) | Pencarian hanya nama+preview; FTS hanya cache lokal 6 hasil; daftar chat paginasi >200 (muat bertahap saat scroll, total/loading jujur); chat baru tanpa cek nomor terdaftar; avatar gagal unduh senyap | Pesan berbintang: jujur belum tersedia |
| 03 Chat Komunitas Demo | Kirim teks+quote, balas, reaksi, salin, bintang/lepas, info pesan, tautan http/https, header info/cari/menu, composer Enter/Shift+Enter, mic/kirim, emoji, stiker, attach foto/video/dokumen/audio/stiker (klasifikasi benar + caption), voice note OGG/Opus (durasi+waveform), mode pilih salin, tema obrolan 3 varian, banner unread sekali, auto-scroll cerdas + indikator pesan baru, ack live, read-only saluran/pengumuman. Operasi pesan baru — edit, hapus untuk semua (revoke), hapus untuk saya (embedded), teruskan (forward), semat/lepas semat (pin), kirim polling, lokasi, kontak, dan GIF — berfungsi (mock/unit-verified, belum live) | Reaksi tanpa lepas/picker; media tanpa caption pratinjau; audio dibuka pemutar sistem; riwayat paginasi >50 (scroll ke atas/tombol, jangkar posisi, indikator); format *tebal* WA belum dirender; GIF hanya MP4 (`.gif` mentah tanpa transcoding tidak dikirim sebagai GIF); vote polling belum ada; hapus-untuk-saya sinkron tidak terjamin dan absen di WAHA Remote; presence/typing dan read receipt: jalur UI/event dari build sebelumnya dipertahankan, belum smoke live pada finalisasi ini | Kamera dan panggilan VoIP nyata: jujur nonaktif (lihat 18 Panggilan) |
| 04 Info grup | Drawer, deskripsi expand, cari anggota, daftar anggota+admin, media/tautan/dokumen ke Media Hub, bisukan/keluar/bersihkan via menu. Admin grup — tambah/kick/promote/demote, ubah nama/deskripsi/foto, tautan undangan — berfungsi (mock/unit-verified, belum live) dengan gerbang izin (hanya admin/superadmin; UI dan engine memeriksa) | Hitungan media dari pesan termuat; baris anggota membuka menu kirim pesan/blokir | Pesan sementara (disappearing): belum ada |
| 05 Loading | Layar sinkronisasi indeterminate jujur, selesai saat data termuat | Progress persen tidak ada (engine tak melaporkan); tanpa tombol batal | — |
| 06 Komunitas | Daftar, detail, pengumuman, subgrup diikuti buka chat, refresh, pohon komunitas persisten (parent, pengumuman, subgrup diikuti/belum). Buat komunitas, buat grup di dalam komunitas, gabung via tautan undangan — berfungsi (mock/unit-verified, belum live) | Nama subgrup fallback JID; timeout per komunitas + error parsial dilaporkan | Jelajahi/undang/keluar komunitas di luar jalur di atas: sebagian; komunitas di WAHA Remote tidak ada endpoint resminya (jujur nonaktif per capability) |
| 07 Diarsipkan | Kembali, klik baris, batalkan arsip, arsipkan dari menu chat, empty state, loading/kosong/error dibedakan + muat ulang | Tanpa pencarian arsip; menu baris hanya batal arsip | Keep-archived setting belum ada UI |
| 08 Status daftar | Daftar terkelompok 24 jam, refresh (error kini banner), status saya, buat status teks+warna, foto/video+caption | Satu baris per item; status sendiri tanpa penonton; seen hanya sesi ini | Privasi status, bisukan kontak, hapus status sendiri: belum ada |
| 09 Status viewer | Prev/next+panah, progress+auto-advance 5 dtk, jeda, tutup, unduh&buka, balas | Balasan = DM tanpa quote status; hati = pesan teks (dilabeli jujur); video tak inline | Opsi status & mute viewer: jujur nonaktif |
| 10 Cari pesan | Input, bersihkan, hasil, klik lompat+highlight, Ctrl+F fokus | Drawer: pesan termuat di obrolan (cakupan dinyatakan, maks 80 hasil); pencarian global storage menjangkau halaman lama yang sudah dimuat (termasuk hasil paginasi) + total hasil; tanpa highlight kata/prev-next | Pencarian server untuk riwayat yang belum pernah dimuat: belum ada |
| 11 Cari kalender | Buka kalender, ganti bulan, pilih tanggal penuh, reset | Bulan awal = bulan berjalan; tanggal masa depan dibatasi | — |
| 12 Menu opsi chat | Info, cari, media, pilih pesan, senyapkan, kunci PIN (gerbang nyata), tema, favorit, label, arsipkan, sematkan chat, tutup, bersihkan (lokal, jujur), keluar grup (konfirmasi), blokir kontak + daftar kontak terblokir (mock/unit-verified, belum live) | Label/favorit/kunci lokal tidak sinkron ponsel; tanya asisten hanya pindah tab | Hapus chat dan tandai belum dibaca: belum ada. Lapor (report) kontak: tidak ada API-nya, jujur nonaktif (501) |
| 13 Filter daftar label | Dropdown label+hitungan, pilih/reset, buat daftar nama/warna | Label lokal saja | Hapus/ubah nama label: belum ada UI |
| 14 Media Hub media | Tab 1-klik, cari (termasuk pengirim), urut, grid, lightbox prev/next, muat lebih | Cursor timestamp; video thumbnail | Ekspor berkas: diganti label jujur "Salin daftar" |
| 15 Media Hub dokumen | Klik buka, menu buka/simpan/folder/lompat, blokir file berbahaya, mode pilih | Tampilkan di folder tak menyeleksi file | — |
| 16 Media Hub tautan | Klik buka, salin URL, lompat, mode pilih | Satu pesan multi-URL banyak baris | — |
| 17 Saluran | Daftar langganan otoritatif + baca berfungsi, indikator unread benar, composer read-only. Buat saluran, gabung/ikuti via tautan — berfungsi (mock/unit-verified, belum live) | Jelajahi saluran publik di luar tautan: sebagian | Relasi grup->channel harfiah tidak ada di protokol whatsmeow; channel tetap baris `is_channel` terpisah (jujur, bukan dipalsukan) |
| 18 Panggilan | Riwayat lokal berfungsi; event panggilan masuk ditangani sebatas yang didukung whatsmeow, termasuk `RejectCall` | Simulasi hanya demo berlabel | Panggilan VoIP media nyata jujur nonaktif: whatsmeow tidak mendukung media VoIP (hanya event + `RejectCall`); UI panggilan tidak berpura-pura tersambung |
| 19 Asisten | Ringkasan lokal belum-dibaca berfungsi dan dilabeli eksperimental. Provider AI OpenAI-compatible untuk ringkasan chat: endpoint/model dikonfigurasi pengguna, API key disimpan di keyring sistem (bukan plaintext), plumbing end-to-end mock/unit-verified, belum live | Ringkasan bergantung provider yang dikonfigurasi pengguna; tanpa provider, jalur lokal eksperimental | Server MCP asisten belum berjalan (konfigurasi saja, dilabeli jujur) |
| 20 Setelan | Mayoritas berfungsi+tersimpan, termasuk notifikasi desktop (toast Windows pesan masuk dengan privasi PIN/mute, mock/unit-verified, belum smoke live), gerak dikurangi (reduced-motion, termasuk deteksi Windows), zoom UI | Samarkan preview notifikasi mengikuti gerbang PIN/mute | Edit profil sebagian; sebagian setelan lokal tidak sinkron ponsel |
| 21 Profil | Tampil profil/nomor kanonis (identitas LID<->PN; digit `@lid` tidak pernah diformat sebagai nomor telepon) | `@lid` tanpa nomor PN diketahui tampil sebagai penanda jujur, bukan nomor karangan | Ubah foto/nama profil: sebagian/belum lengkap |
| 22 Chat baru | Daftar kontak, cari, klik membuka/membuat chat, kirim pesan dari menu kontak/anggota grup; buat grup dari alur ini (mock/unit-verified, belum live) | Tanpa cek nomor terdaftar di WhatsApp sebelum membuat chat | — |

Golden 17-22 ditambahkan pada build ini; sejak sanitasi 2026-12-14 golden
18/19/22 dihapus karena memuat nama lama, tersisa 01-17, 20, 21.

## Backend dan infrastruktur build ini

| Area | Status |
|---|---|
| Operasi pesan | Edit, hapus untuk semua (revoke), hapus untuk saya (embedded), teruskan, semat/lepas semat, polling (kirim; vote belum), lokasi, kontak, GIF MP4 saja — mock/unit-verified, belum live |
| Grup/komunitas/saluran | Buat grup, buat komunitas (+grup di dalamnya), buat saluran, gabung via tautan undangan, admin grup dengan gerbang izin — mock/unit-verified, belum live |
| Blokir | Blokir/buka blokir + daftar kontak terblokir (cache storage) — mock/unit-verified, belum live. Report: tidak ada API, jujur nonaktif (501) |
| Pairing code | Tab kode pairing; embedded whatsmeow `PairPhone`; WAHA Remote endpoint resmi `auth/request-code` — mock/unit-verified, belum live |
| Paginasi riwayat | Daftar chat >200 dan pesan >50 dengan cursor/total, muat bertahap, indikator loading/total jujur — mock/unit-verified, belum live |
| Notifikasi desktop | Toast Windows (WinRT) pesan masuk dengan privasi PIN/mute — mock/unit-verified, belum smoke live |
| Voice note | Kirim OGG/Opus dengan durasi dan waveform (bukan lagi WAV) — mock/unit-verified, belum live |
| Provider AI | OpenAI-compatible untuk ringkasan chat; API key di keyring sistem — mock/unit-verified, belum live |
| WAHA Remote | Adapter endpoint resmi WAHA + capability per engine (`docs/WAHA_REMOTE_MAPPING.md`); fitur tanpa endpoint resmi (mis. komunitas, hapus-untuk-saya) jujur nonaktif per capability, kegagalan dilaporkan banner, bukan senyap — mock HTTP-verified, belum live |
| Encoding chatId | `@` pada chatId di-percent-encode (`%40`) di path endpoint WAHA, dengan test |
| Screenshot headless | Harness screenshot demo headless CPU menghasilkan PNG (`--demo-screen`, `--window`, `--screenshot`) tanpa sesi desktop interaktif; bukti PNG + diff golden di `shots/` |
| Golden FigCraft | 01-17, 20, 21 (18/19/22 dihapus saat sanitasi nama demo 2026-12-14) |
| Installer | Inno Setup (`packaging/wahadesk.iss`, `scripts/build-installer.ps1`); `scripts/build-release.ps1` membangun release + staging + `SHA256SUMS.txt` lalu mendelegasikan installer ke `dist/installer/` bila ISCC tersedia. Installer tidak dijalankan untuk memasang app selama finalisasi |

## Diff visual terhadap golden (data demo, 1440x900)

`python scripts/visual_diff.py docs/golden/<golden>.png shots/<shot>.png
--json shots/<shot>.diff.json` (toleransi selisih kanal maks <= 8):

| Layar | Similarity keseluruhan | MAE | Exact % | Within % |
|---|---|---|---|---|
| 02 Chat filter grup | 96,328% | 9,363 | 69,275 | 78,829 |
| 03 Chat Komunitas Demo | 96,214% | 9,655 | 68,972 | 78,603 |
| 08 Status daftar | 98,454% | 3,942 | 92,776 | 93,577 |
| 12 Menu opsi chat | 94,487% | 14,058 | 51,068 | 61,574 |
| 17 Saluran (`shots/channels.png`) | 96,397% | 9,188 | 63,524 | 70,235 |

Per wilayah untuk 17 Saluran: rail 97,219%, sidebar 97,362%, header
96,659%, kanvas 95,787%, composer 96,856% (detail di
`shots/channels.diff.json`). Angka ini kemiripan piksel terhadap desain
FigCraft dengan data demo, bukan bukti fungsi live.

## Batas jujur yang tetap berlaku

1. Panggilan VoIP media tidak didukung whatsmeow (hanya event panggilan
   + `RejectCall`); UI panggilan jujur nonaktif, tidak ada media suara/
   video nyata.
2. Lapor (report) kontak tidak ada API-nya; jujur nonaktif (501).
3. Pack stiker terpasang di HP tidak dapat didaftar lewat protokol
   whatsmeow; hanya pack yang diketahui (pesan pack/favorit/recent)
   yang tampil.
4. Emoji memakai Twemoji (CC BY 4.0, atribusi di
   `crates/app/assets/emoji/ATTRIBUTION.md`), bukan set emoji resmi
   WhatsApp yang properti Meta dan tidak disalin.
5. Relasi grup->channel harfiah tidak ada di protokol whatsmeow;
   channel tetap baris `is_channel` terpisah.
6. Hapus-untuk-saya: sinkronisasi ke perangkat lain tidak terjamin dan
   fitur ini absen di WAHA Remote.
7. GIF hanya MP4; berkas `.gif` mentah tidak di-transcode menjadi GIF.
8. Vote polling belum ada (kirim polling berfungsi mock/unit-verified).
9. Komunitas di WAHA Remote tidak ada endpoint resminya; jujur
   nonaktif per capability.
10. Belum smoke-test akun asli untuk: toast Windows, pairing code,
    buat/admin grup-komunitas-saluran, operasi pesan
    (edit/hapus/teruskan/semat/polling/lokasi/kontak/GIF), blokir,
    paginasi skala besar, voice OGG/Opus, provider AI, dan WAHA Remote.
    Statusnya mock/unit-verified, bukan terbukti live.

## Bug kritis yang ditemukan & diperbaiki (audit 2026-12-12)

1. Empat popover + kalender tak bisa dibuka (any_click frame pembuka) — guard frame.
2. Chevron/klik-kanan membuka chat & menandai terbaca — menu tanpa membuka chat.
3. Arsipkan/Sematkan tak ada di UI — ditambahkan; Keluar grup untuk saluran disembunyikan; menu di-clamp.
4. Logout tanpa konfirmasi — dialog konfirmasi sidebar+settings.
5. PIN gate bisa dilewati (cari/drawer/hub/menu) + fallback PIN 1234 — digerbang, fallback dihapus.
6. Favorit toggle salah setelah restart; label bocor antar-akun — hidrasi + LoadLabels saat ganti akun.
7. parse_hex_color panic multibyte — validasi ASCII hex.
8. Video/GIF/m4a salah klasifikasi jadi dokumen; caption dibuang — klasifikasi+override+caption.
9. Spam FetchGroupInfo tiap frame; MessagesLoaded membajak chat; SendResult mengosongkan draft chat lain; reply hilang saat gagal — guard per-chat.
10. Read-only dilewati attach/stiker — gerbang semua jalur kirim.
11. Tema obrolan mati; kalender hardcode Des 2026 + tanggal bergeser — tema nyata 3 varian, tanggal penuh.
12. State antar-chat tak direset; banner unread menetap; scroll dipaksa — reset, banner sekali, auto-scroll cerdas.
13. Kegagalan senyap reaksi/media/stiker/voice/status/arsip/bisu/semat/logout — banner error.
14. Ack tak live; bintang tak tersambung — WS message.ack + StarMessage.
15. Panggilan/asisten/MCP/ekspor/hati status menyesatkan — dilabeli jujur/nonaktif.
16. Tombol mati komunitas/status; mute viewer; draft status salah kirim; Media Hub seleksi bocor; toggle setelan mati/tak tersimpan; indikator saluran permanen; QR tak auto-refresh — diperbaiki.

## Perbaikan issue live 2026-12-13 (branch fix/live-issues-audit)

1. Nomor +62 bukan nomor asli: lapisan identitas LID<->PN di engine
   (SenderAlt/RecipientAlt, PhoneNumberToLidMappings, Store.LIDMap);
   digit @lid tidak pernah diformat sebagai nomor telepon; chat LID lama
   digabung ke baris PN kanonis. @lid tanpa PN diketahui tampil sebagai
   penanda jujur, bukan nomor karangan.
2. Nama kontak tampil nomor: prioritas nama tersimpan > pushname >
   bisnis > nomor PN terformat; nama placeholder digit tidak lagi
   mengunci/menimpa nama asli di engine maupun storage; data lama sembuh.
3. Arsip/Status/Channel tidak loading: fetch per halaman dengan filter
   SQL/endpoint (bukan jendela 200 teratas), event app-state
   Archive/Pin/Mute/MarkChatAsRead + rekonsiliasi LocalChatSettings,
   status 24 jam terkelompok, channel dari daftar langganan otoritatif;
   tiap halaman membedakan loading/kosong/error + muat ulang.
4. Klik kanan reply/kirim/preview: ReplyTarget terstruktur (participant
   JID kanonis, tipe+caption asli), QuotedMessage sesuai tipe, kutipan
   tersimpan di bubble pengirim; "Kirim pesan" dari menu chat/anggota
   grup; klik foto/video membuka viewer, preview gagal bisa dicoba lagi.
5. Stiker belum tersinkron: ingest Recent/Favorite dari HistorySync +
   app-state favorit, pagination + filter per sesi (tidak tercampur
   antar-akun), kegagalan unduh terlihat dan bisa di-refresh.
   Batas jujur: pack stiker terpasang di HP tidak dapat didaftar lewat
   protokol whatsmeow; hanya pack yang diketahui (pesan pack/favorit/
   recent) yang tampil.
6. Emoji: sprite Twemoji (CC BY 4.0, atribusi di
   crates/app/assets/emoji/ATTRIBUTION.md) konsisten di bubble, picker
   berkategori+cari+skin tone+recent, reaksi, dan status; sekuens
   ZWJ/skin-tone utuh. Batas jujur: set emoji resmi WhatsApp adalah
   properti Meta dan tidak disalin; Twemoji adalah pengganti sah
   terdekat.
7. Grup komunitas/channel tidak tampil: pohon komunitas persisten
   (parent, pengumuman, subgrup diikuti/belum), relasi grup->komunitas
   mengalir ke daftar chat, timeout per komunitas + error parsial
   dilaporkan. Batas jujur: relasi grup->channel harfiah tidak ada di
   protokol whatsmeow; channel tetap baris is_channel terpisah.

Catatan sanitasi 2026-12-14: nama grup/orang pada data demo lama ternyata sama dengan isi WhatsApp pemilik, bukan fiktif. Seluruh nama demo diganti nama contoh generik (mis. Grup Demo Komunitas, Andi Contoh, @pengguna_demo) di kode demo, dokumen, spesifikasi UI, dan dokumen FigCraft; screenshot `shots/` dan golden layar 02-04, 06-16 dirender ulang dari data demo tersanitasi, dan golden 18/19/22 yang memuat nama lama dihapus. Angka kemiripan visual sebelum tanggal ini adalah catatan historis terhadap golden lama.
