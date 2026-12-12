# Relasi komunitas, grup, dan channel (issue 7)

## Yang ada di protokol whatsmeow

- **Komunitas** adalah grup parent (`GroupInfo.IsParent`).
- **Subgrup** terhubung ke komunitas lewat `GroupInfo.LinkedParentJID`.
- **Grup pengumuman** adalah subgrup default (`IsDefaultSubGroup`).
- Subgrup yang **belum diikuti** hanya terlihat lewat
  `GetSubGroups(communityJID)`, yang mengembalikan `GroupLinkTarget`
  (JID, nama, flag pengumuman) â€” tanpa jumlah anggota/deskripsi.
- **Channel** (`@newsletter`) diambil terpisah lewat
  `GetSubscribedNewsletters`. `NewsletterMetadata` di whatsmeow hanya berisi
  ID, state, thread metadata (nama, deskripsi, jumlah subscriber, gambar,
  pengaturan reaksi) dan viewer metadata (mute, role).

## Yang tidak ada di protokol

Tidak ada field parent/linked/komunitas pada metadata newsletter, dan tidak
ada relasi grup <-> channel. Jadi "grup yang ter-assign ke channel" dalam arti
harfiah **tidak dapat ditampilkan** dari data protokol yang tersedia;
WahaDesk tidak mengarang relasi tersebut. Channel ditampilkan terpisah di tab
Saluran, komunitas beserta subgrupnya di halaman Komunitas. Bila pengguna
menyebut komunitas sebagai "channel", subgrup komunitas itulah yang kini
tampil lengkap di halaman Komunitas.

## Model data WahaDesk

- Engine menyimpan pohon komunitas secara persisten di tabel `communities`
  dan `community_subgroups` (cache engine), dan mengaliri
  `community_jid`/`community_name`/`is_announcement` ke baris `chats`
  subgrup yang diikuti + pengumuman, termasuk yang belum punya percakapan.
  Parent ditandai `is_community_parent` dan tidak tampil sebagai grup biasa.
  Subgrup yang bisa diikuti hanya hidup di tabel pohon, bukan sebagai chat.
- Endpoint `GET /api/{session}/communities` menyegarkan pohon secara live
  dengan timeout per komunitas (paralel terbatas) di dalam deadline
  keseluruhan. Kegagalan sebagian tercatat di field `error` node komunitas
  itu; data tersimpan dipakai sebagai fallback dan ditandai sebagai data
  tersimpan. Nama subgrup/pengumuman berasal dari `GroupInfo`/
  `GroupLinkTarget`, bukan dari jendela chat, sehingga tidak tampil sebagai
  JID mentah.
- Overview chat membawa `communityJid`/`communityName`/`isAnnouncement`
  (aditif), sehingga daftar chat menandai grup komunitas tanpa membuka info
  grup terlebih dahulu.
- App menyimpan pohon yang sama di storage lokal (migrasi `0008_communities`)
  dan menampilkannya seketika saat halaman Komunitas dibuka, lalu
  menyegarkannya. Keadaan loading/kosong/error dibedakan dan error punya
  tombol coba lagi.
- Perubahan keanggotaan tanpa reconnect: event `JoinedGroup` dan perubahan
  relasi/nama pada `GroupInfo` memicu sinkronisasi ulang pohon;
  `NewsletterJoin`/`NewsletterLeave` memperbarui daftar channel. Sinkronisasi
  komunitas dan channel punya timeout sendiri-sendiri dan berjalan paralel,
  sehingga kegagalan satu sumber tidak menghilangkan sumber lain. Daftar
  channel yang diikuti bersifat otoritatif: channel yang sudah ditinggalkan
  dihapus dari tab Saluran.
