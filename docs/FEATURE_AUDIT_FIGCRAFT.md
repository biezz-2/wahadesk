terbaca — menu tanpa membuka chat.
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
blokir/lapor, buat grup/komunitas/saluran, admin grup, pairing code,
pagination riwayat (200 chat/50 pesan), reaksi/edit/revoke masuk dari lawan,
panggilan VoIP, integrasi provider AI asisten + server MCP, pemetaan endpoint
WAHA Remote, voice note OGG/Opus (sekarang WAV), notifikasi desktop.
