# Audit Fitur FigCraft WahaDesk (2026-12-12)

Audit fungsional 16 layar `Design/whatsapp-web-ui.figcraft` terhadap kode di
RADS. Metode: telusur handler tiap elemen interaktif sampai efek nyata
(state/perintah worker/engine), 4 wilayah audit paralel, perbaikan di branch
`fix/figcraft-feature-audit`, verifikasi `cargo test --workspace` dan
screenshot demo. Backend nyata adalah engine Go tertanam berbasis whatsmeow
(meniru sebagian path WAHA + endpoint kustom), bukan WAHA API murni.

> **Catatan integrasi 2026-12-13** (branch `feat/integrate-remaining-backend`):
> baris matriks di bawah yang menyatakan pairing code, paginasi riwayat,
> edit/revoke/hapus-untuk-saya/teruskan/semat pesan, polling/lokasi/kontak/
> GIF-MP4, blokir kontak, buat grup/komunitas/saluran, admin grup, provider
> AI ringkasan, dan notifikasi desktop "belum ada / jujur nonaktif" sudah
> **kedaluwarsa** — fitur-fitur itu terimplementasi dan ter-merge (mock/test
> hijau; belum smoke-test akun asli). Pengecualian yang tetap jujur: lapor
> (report) kontak tidak ada API-nya (501), panggilan VoIP nyata belum ada,
> dan sebagian fitur WAHA Remote nonaktif beralasan sesuai capability.
> Pembaruan matriks final menyusul oleh koordinator.
Status: **Berfungsi** = terbukti handler sampai efek; **Sebagian** = jalan
dengan batasan; **Jujur nonaktif** = butuh backend, UI menyatakan alasannya;
**Belum ada** = tidak ada UI/backend.

## Matriks per layar

| Layar | Berfungsi | Sebagian / batasan | Jujur nonaktif / belum ada |
|---|---|---|---|
| 01 Login | QR tampil, segarkan QR (sesi yang tampil), auto-refresh QR 25 dtk, bantuan FAQ, kembali ke Chat, tetap masuk (dipersist) | Login sesi non-default/remote tidak otomatis; multi-akun QR | Pairing code 8 karakter: tab QR | Kode pairing (nomor internasional, salin, kedaluwarsa/refresh, galat jujur); embedded whatsmeow PairPhone, WAHA Remote endpoint resmi auth/request-code; belum diuji pairing akun asli |
| 02 Chat filter grup | Rail Chat/Status/Komunitas/Setelan/Media, badge unread, pencarian chat, chip Semua/Belum dibaca/Favorit/Grup/Daftar, baris Diarsipkan selalu tampil, klik baris, chevron/klik-kanan menu tanpa membuka chat, menu sidebar, chat baru, ganti akun | Pencarian hanya nama+preview; FTS hanya cache lokal 6 hasil; daftar chat paginasi >200 (muat bertahap saat scroll, total/loading jujur); chat baru tanpa cek nomor terdaftar; avatar gagal unduh senyap | Pesan berbintang: jujur belum tersedia. Buat grup/pilih kontak: belum ada |
| 03 Chat Komunitas Demo | Kirim teks+quote, balas, reaksi, salin, bintang/lepas, info pesan, tautan http/https, header info/cari/menu, composer Enter/Shift+Enter, mic/kirim, emoji, stiker, attach foto/video/dokumen/audio/stiker (klasifikasi benar + caption), voice note, mode pilih salin, tema obrolan 3 varian, banner unread sekali, auto-scroll cerdas + indikator pesan baru, ack live, read-only saluran/pengumuman | Reaksi tanpa lepas/picker; media tanpa caption pratinjau; audio dibuka pemutar sistem; riwayat paginasi >50 (scroll ke atas/tombol, jangkar posisi, indikator); format *tebal* WA belum dirender; teruskan mode pilih = salin teks ke composer; hapus mode pilih lokal | Edit/hapus pesan, semat pesan, blokir/lapor, polling/lokasi/kontak/GIF/kamera, typing/presence, read receipt terkirim, panggilan: butuh backend, UI jujur |
| 04 Info grup | Drawer, deskripsi expand, cari anggota, daftar anggota+admin, media/tautan/dokumen ke Media Hub, bisukan/keluar/bersihkan via menu | Hitungan media dari 50 pesan termuat; baris anggota tak bisa diklik | Admin grup (tambah/kick/promote), ubah nama/foto/deskripsi, blokir/lapor, pesan sementara: belum ada |
| 05 Loading | Layar sinkronisasi indeterminate jujur, selesai saat data termuat | Progress persen tidak ada (engine tak melaporkan); tanpa tombol batal | — |
| 06 Komunitas | Daftar, detail, pengumuman, subgrup diikuti buka chat, refresh | Nama subgrup fallback JID | Gabung subgrup, tambah grup, buat/jelajahi/undang/keluar komunitas: jujur nonaktif/belum ada (backend) |
| 07 Diarsipkan | Kembali, klik baris, batalkan arsip, arsipkan dari menu chat, empty state | Tanpa pencarian arsip; menu baris hanya batal arsip | Keep-archived setting belum ada UI |
| 08 Status daftar | Daftar, refresh (error kini banner), status saya, buat status teks+warna, foto/video+caption | Satu baris per item; status sendiri tanpa penonton; seen hanya sesi ini | Privasi status, bisukan kontak, hapus status sendiri: belum ada |
| 09 Status viewer | Prev/next+panah, progress+auto-advance 5 dtk, jeda, tutup, unduh&buka, balas | Balasan = DM tanpa quote status; hati = pesan teks (dilabeli jujur); video tak inline | Opsi status & mute viewer: jujur nonaktif |
| 10 Cari pesan | Input, bersihkan, hasil, klik lompat+highlight, Ctrl+F fokus | Drawer: pesan termuat di obrolan (cakupan dinyatakan, maks 80 hasil); pencarian global storage menjangkau halaman lama yang sudah dimuat + total hasil; tanpa highlight kata/prev-next | Pencarian server untuk riwayat yang belum pernah dimuat: belum ada |
| 11 Cari kalender | Buka kalender, ganti bulan, pilih tanggal penuh, reset | Bulan awal = bulan berjalan; tanggal masa depan dibatasi | — |
| 12 Menu opsi chat | Info, cari, media, pilih pesan, senyapkan, kunci PIN (gerbang nyata), tema, favorit, label, arsipkan, sematkan, tutup, bersihkan (lokal, jujur), keluar grup (konfirmasi) | Label/favorit/kunci lokal tidak sinkron ponsel; tanya asisten hanya pindah tab | Hapus chat, tandai belum dibaca, blokir: belum ada |
| 13 Filter daftar label | Dropdown label+hitungan, pilih/reset, buat daftar nama/warna | Label lokal saja | Hapus/ubah nama label: belum ada UI |
| 14 Media Hub media | Tab, cari (termasuk pengirim), urut, grid, lightbox prev/next, muat lebih | Cursor timestamp; video thumbnail | Ekspor berkas: diganti label jujur "Salin daftar" |
| 15 Media Hub dokumen | Klik buka, menu buka/simpan/folder/lompat, blokir file berbahaya, mode pilih | Tampilkan di folder tak menyeleksi file | — |
| 16 Media Hub tautan | Klik buka, salin URL, lompat, mode pilih | Satu pesan multi-URL banyak baris | — |

## Di luar 16 layar (panel kode)

| Panel | Status |
|---|---|
| Saluran | Daftar+baca berfungsi; indikator unread benar; composer read-only. Jelajahi/ikuti/buat saluran: belum ada |
| Panggilan | Jujur nonaktif di live (engine tak mendukung VoIP); simulasi hanya demo berlabel. Riwayat lokal berfungsi |
| Asisten | Ringkasan lokal belum-dibaca berfungsi dan dilabeli eksperimental; provider AI belum tersambung ke chat; MCP hanya konfigurasi, server belum berjalan (dilabeli jujur) |
| Setelan | Mayoritas berfungsi+tersimpan; samarkan preview notifikasi jujur nonaktif (belum ada notifikasi desktop); edit profil belum ada |
| Mode WAHA Remote | Sebagian: endpoint kustom engine tertanam tidak ada di WAHA asli, fitur terkait gagal; kegagalan kini dilaporkan banner, bukan senyap. Pemetaan endpoint WAHA asli pekerjaan lanjutan |

## Bug kritis yang ditemukan & diperbaiki (branch ini)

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

## Keterbatasan tersisa (butuh backend/pekerjaan lanjutan)

Presence/typing, read receipt terkirim, edit/hapus/teruskan-asli/semat pesan,
blokir/lapor, buat grup/komunitas/saluran, admin grup, reaksi/edit/revoke masuk dari lawan,
panggilan VoIP, integrasi provider AI asisten + server MCP, pemetaan endpoint
WAHA Remote, voice note OGG/Opus (sekarang WAV), notifikasi desktop.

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
