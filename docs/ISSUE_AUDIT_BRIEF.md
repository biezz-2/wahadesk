# Brief Audit Issue Live WahaDesk

Tanggal: 2026-12-13. Basis kode: branch `fix/live-issues-audit` @ `93214a0`
(worktree `wahadesk-livefix`). Dokumen ini adalah brief kerja untuk subagent
S3–S10: dugaan akar masalah berbasis bukti kode (`file:baris`), file terkait,
kriteria selesai, cara uji, dan batas wilayah agar tidak konflik. Belum ada
perbaikan kode di dokumen ini.

Issue dari pengguna (live, setelah exe hasil audit FigCraft dipakai):

1. Nomor Indonesia yang tampil bukan nomor asli (dugaan LID).
2. Nama kontak tampil sebagai nomor, bukan nama tersimpan.
3. Halaman Arsip/Status/Channel dll belum ter-load.
4. Klik kanan: reply / send message / preview foto-video belum benar.
5. Stiker belum tersinkron semua.
6. Emoji bukan emoji resmi WhatsApp.
7. Grup yang ter-assign ke channel/komunitas belum tampil.
8. Audit mendetail + exe final.

Aturan privasi untuk semua verifikasi live: jangan menyalin nomor/nama kontak
asli ke dokumen, log, atau laporan. Bentuk teredaksi saja: suffix JID
(`@lid`, `@s.whatsapp.net`, `@g.us`, `@newsletter`, `@broadcast`), panjang
digit user-part, dan hitungan agregat (mis. "12 dari 200 chat berakhiran
@lid"). Nama grup/komunitas/channel juga tidak disalin.

## Peta arsitektur singkat

```
WhatsApp (whatsmeow, Go)
  engine/wahadesk-engine/main.go        event WA, cache SQLite engine, HTTP API, WS broadcast
  engine/wahadesk-engine/endpoints_f2.go capabilities, group info, communities, chat state, post status
        |  HTTP JSON + WebSocket (127.0.0.1, port ephemeral, API key)
crates/waha-client/  client.rs (REST), dto.rs (DTO -> domain), ws.rs, backend.rs
        |
crates/app/src/worker.rs   tokio worker: AppCommand (UI->worker) / AppEvent (worker->UI),
                           storage lokal, unduh media/avatar/stiker, WS listener + backfill
crates/storage/src/lib.rs  SQLite lokal app (chats/messages/accounts/labels/settings)
crates/core/src/models.rs  domain: Chat, Message, GroupMetadata, CommunitySummary, ...
        |
crates/app/src/app_state.rs  state + render root + handler AppEvent + dispatch AppCommand
crates/app/src/ui/*.rs       chat_list, conversation, composer, archived_view, status_view,
                             communities_view, right_drawer, overlays, media_viewer, nav_rail, ...
crates/app/src/embedded_engine.rs  spawn sidecar wahadesk-engine di samping exe
crates/app/src/demo.rs       data demo sintetis + preset layar (--demo-screen / WAHADESK_DEMO_SCREEN)
```

Alur data penting:

- Engine menerima event whatsmeow di `onWAEvent` (`engine/wahadesk-engine/main.go:716`)
  dan menulis cache SQLite engine (tabel `chats`, `messages`, `stickers`,
  skema di `main.go:254`). UI tidak membaca cache engine langsung; UI membaca
  storage lokal app yang diisi worker dari REST engine.
- Worker memuat chat lewat `list_chats(..., 200, 0)` di banyak titik
  (`crates/app/src/worker.rs:710,809,842,1253`) lalu `storage.upsert_chat`
  dan emit `ChatsLoaded`; UI mengganti `self.chats` (`app_state.rs:1445`).
  Semua halaman daftar (Chats/Archived/Channels/Communities) memfilter
  `self.chats` yang sama di memori; tidak ada fetch per halaman kecuali
  Status dan Communities (lihat Issue 3).
- Event WS engine: `message`, `message.ack`, `history.synced`,
  `session.status`. Worker menanganinya di `worker.rs:661`; pada
  `history.synced`/`WORKING` worker memuat ulang 200 chat (`worker.rs:698`).
- Kirim pesan: UI `trigger_send` (`app_state.rs:1957`) -> `AppCommand::SendMessage`
  (`worker.rs:77`) -> `client.send_text_with_reply` (`crates/waha-client/src/client.rs:550`)
  -> `POST /api/sendText` -> `handleSendText` (`main.go:1546`) -> whatsmeow
  `SendMessage`. Echo lokal dibuat worker (`worker.rs:1440`) dan engine juga
  menyimpan pesannya sendiri (`main.go:1602`).

Batas-batas (cap) yang relevan di seluruh brief:

| Cap | Nilai | Lokasi |
|---|---|---|
| Chat overview per fetch | 200 (limit maks) | `main.go:1459`, `client.rs:360`, worker selalu `200, 0` |
| Chat storage lokal per list | 200 (`MAX_PAGE_SIZE`) | `crates/storage/src/lib.rs:15,485` |
| Pesan per chat per fetch | 50 | `main.go:1495`, `client.rs:396`, worker `50` |
| Status per fetch | 100, tanpa filter 24 jam | `main.go:1274` |
| Stiker per fetch engine | 60 | `main.go:1366` |
| Stiker didekode worker | 40 pertama, sekuensial | `worker.rs:2033` |
| Stiker history yang diunduh per batch sync | 40 | `main.go:858` |
| Media auto-fetch per batch buka chat | 12 | `app_state.rs:1912` |
| Ukuran media maks | 25 MB | `main.go:1056` |

## Endpoint engine yang ada

Route terdaftar di `main.go:115`–`126`; route session-scoped di
`handleSessionScopedRoutes` (`main.go:1238`), pola `/api/{session}/...`.

| Method & path | Handler | Catatan |
|---|---|---|
| `GET /ping` | inline `main.go:115` | tanpa auth |
| `GET /ws` | `handleWS` `main.go:1810` | broadcast event |
| `GET /api/capabilities` | `endpoints_f2.go:88` | flag fitur; `appstate_sync: true` walau event app-state masuk belum ditangani (Issue 3) |
| `GET/POST /api/sessions` | `handleSessions` `main.go:1111` | daftar/buat sesi; memuat `pushName` akun sendiri |
| `POST /api/sessions/{name}/start\|logout` | `handleSessionActions` `main.go:1162` | |
| `POST /api/sendText` | `handleSendText` `main.go:1546` | termasuk reply (Issue 4) |
| `POST /api/sendMedia` | `handleSendMedia` `main.go:1606` | image/sticker/video/gif/document/audio |
| `POST /api/react` | `handleReact` `main.go:1877` | |
| `GET /api/stickers/{sha256}` | `handleServeSticker` `main.go:1213` | file stiker per hash |
| `GET /api/{s}/communities` | `handleCommunities` `endpoints_f2.go:216` | Issue 7 |
| `GET /api/{s}/groups/{jid}/info` | `handleGroupInfo` `endpoints_f2.go:141` | anggota + parent komunitas |
| `POST /api/{s}/groups/{jid}/leave` | `handleLeaveGroup` `endpoints_f2.go:313` | |
| `POST /api/{s}/chats/{jid}/state` | `handleChatState` `endpoints_f2.go:434` | mute/pin/archive/mark_read/star via app-state keluar |
| `GET /api/{s}/statuses` | inline `main.go:1273` | dari cache `status@broadcast` |
| `POST /api/{s}/statuses` | `handlePostStatus` `endpoints_f2.go:343` | |
| `GET /api/{s}/auth/qr` | inline `main.go:1310` | |
| `GET /api/{s}/avatar/{jid}` | inline `main.go:1320` | cache file + `GetProfilePictureInfo` |
| `GET /api/{s}/stickers` | inline `main.go:1363` | `LIMIT 60`, tanpa filter sesi |
| `GET /api/{s}/media/{msgId}` (`?thumb=1`) | inline `main.go:1388` | unduh on-demand dari proto tersimpan |
| `GET /api/{s}/chats/overview?limit&offset` | inline `main.go:1458` | urut pinned, `last_message_ts DESC` |
| `GET /api/{s}/chats/{jid}/messages?limit&filter.timestamp.gte` | inline `main.go:1493` | maks 50, urut ts DESC |

Yang TIDAK ada: endpoint kontak/address book, endpoint resolusi LID<->PN,
endpoint daftar channel/newsletter tersendiri, endpoint arsip tersendiri,
endpoint stiker pack/favorit/recent, pagination pesan mundur (sebelum ts),
pencarian server-side. Semua kebutuhan itu harus ditambah atau diselesaikan
di lapisan yang sudah ada.

Versi whatsmeow: `go.mau.fi/whatsmeow v0.0.0-20261130232652-189ca997a8a8`
(`engine/wahadesk-engine/go.mod`). API yang tersedia tapi belum dipakai dan
relevan untuk brief ini (terverifikasi di module cache RADS):

- `types.HiddenUserServer = "lid"`; `MessageInfo.AddressingMode`,
  `SenderAlt`, `RecipientAlt` (alamat alternatif PN/LID per pesan).
- `Store.LIDMap` / `CachedLIDMap.GetPNForLID`, `GetLIDForPN`, `PutLIDMapping`.
- `ContactInfo{Found, FirstName, FullName, PushName, BusinessName, RedactedPhone}`
  (`types/user.go:74`); `RedactedPhone` khusus anggota LID di grup.
- Event app-state: `events.Contact`, `PushName`, `BusinessName`, `Pin`,
  `Mute`, `Archive`, `MarkChatAsRead`, `AppStateSyncComplete`, plus
  `GroupInfo`, `NewsletterJoin/Leave/MuteChange`, `ChatPresence`,
  `OfflineSyncCompleted`. Engine saat ini hanya menangani Connected,
  Disconnected, LoggedOut, Receipt, Message, HistorySync (`main.go:716`).
- `HistorySync` proto punya `Pushnames`, `PhoneNumberToLidMappings`,
  `InlineContacts` (PnJID, LidJID, FullName, FirstName, Username),
  `RecentStickers`, `FavoriteStickers` (`[]*StickerMetadata`: URL,
  FileSHA256, FileEncSHA256, MediaKey, Mimetype, DirectPath, IsLottie, ...).
  Engine hanya membaca `Conversations` dan `StatusV3Messages`
  (`main.go:782,807`).
- App-state key `favoriteSticker`, `removeRecentSticker`,
  `recent_emoji_weights_action` ada di whatsmeow (`appstate/keys.go:42,51`).

## Issue 1 — Nomor Indonesia tampil bukan nomor asli (LID)

Gejala: nomor yang ditampilkan berformat Indonesia (+62 ...) tetapi bukan
nomor asli kontak.

Bukti kode:

- Tidak ada penanganan `@lid` sama sekali di engine maupun Rust:
  `git grep -i '@lid'` kosong; satu-satunya kesadaran LID adalah
  `p.PhoneNumber` peserta grup di `endpoints_f2.go:168`.
- `formatPhoneFromJID` (`main.go:581`) memformat user-part JID apa pun:
  bila panjang >= 10 dan berawalan `62`, hasilnya `+62 xxx-xxxx-...`
  (`main.go:589`); selain itu `+<user-part>`. Fungsi ini tidak memeriksa
  suffix server, jadi user-part LID yang kebetulan berawalan 62 tampil
  persis seperti nomor Indonesia asli, dan LID lain tampil sebagai
  "nomor" internasional palsu.
- Jalur masuk pesan tidak memakai alamat alternatif: `onWAEvent` mengambil
  `evt.Info.Chat` dan `evt.Info.Sender` apa adanya (`main.go:735`), tanpa
  `SenderAlt`/`RecipientAlt`/`AddressingMode`. HistorySync mengambil
  `conv.GetID()` dan `key.GetParticipant()` apa adanya (`main.go:808,853`)
  dan mengabaikan `PhoneNumberToLidMappings`/`InlineContacts`.
- Akibatnya chat 1:1 bisa tersimpan dengan `chat_id` berakhiran `@lid`,
  dan pengirim grup tersimpan sebagai JID `@lid`. `sender_phone` diisi dari
  JID itu (`main.go:911`), lalu UI menampilkannya di header bubble grup
  (`crates/app/src/ui/conversation.rs:1121,1283`) dan drawer anggota
  (`crates/app/src/ui/right_drawer.rs:610`).
- `extractContextQuote` membentuk pengirim kutipan sebagai `+<user-part>`
  (`main.go:557`), juga tanpa cek suffix.
- Sebaliknya `handleGroupInfo` sudah benar sebagian: memakai
  `p.PhoneNumber` bila ada (`endpoints_f2.go:167`), tetapi fallback-nya
  tetap `formatPhoneFromJID(pjid)` walau `pjid` adalah LID, dan
  `RedactedPhone` dari `ContactInfo` tidak pernah dipakai.
- Dampak turunan: avatar diminta dengan JID LID (`conversation.rs:1063`,
  `app_state.rs:1387`), reply `Participant` bisa berisi JID LID atau bahkan
  nama tampilan (Issue 4), dan chat yang sama bisa muncul dua kali
  (sekali `@lid`, sekali `@s.whatsapp.net`) karena tidak ada kanonikalisasi.

Dugaan akar terkuat: engine tidak punya lapisan identitas LID<->PN sama
sekali; semua JID diperlakukan sebagai nomor telepon. Perbaikan harus di
engine (satu-satunya lapisan yang punya `Store.LIDMap`, `SenderAlt`, dan
mapping HistorySync), bukan tambalan format di UI.

Arah perbaikan (untuk S3, keputusan detail di tangan S3 + koordinator):

1. Fungsi identitas tunggal di engine: normalisasi JID masuk
   (Chat/Sender/Participant/konversasi history) ke JID kanonis + simpan
   pasangan LID/PN dari `SenderAlt`/`RecipientAlt`,
   `PhoneNumberToLidMappings`, `InlineContacts` ke `Store.LIDMap`
   (`PutLIDMapping`) dan/atau tabel cache sendiri.
2. `formatPhoneFromJID` hanya memformat JID `@s.whatsapp.net`; untuk
   `@lid` tanpa PN diketahui, tampilkan penanda jujur (mis. nama/pushname
   atau `RedactedPhone`), jangan mengarang nomor.
3. Migrasi/penyembuhan cache lama: baris `chats`/`messages` dengan
   `@lid` yang PN-nya kini diketahui harus digabung/di-rekey, atau minimal
   overview/messages mengembalikan identitas teresolusi. Tanpa ini,
   perbaikan hanya berlaku untuk pesan baru.
4. DTO boleh ditambah field aditif (mis. `phone`, `lid`) bila UI butuh
   membedakan; jaga kompatibilitas WAHA remote (field opsional).

File terkait: `engine/wahadesk-engine/main.go` (event, history,
`resolveChatName`, `formatPhoneFromJID`, overview, messages, statuses),
`engine/wahadesk-engine/endpoints_f2.go` (group info),
`crates/waha-client/src/dto.rs`, `crates/storage/src/lib.rs` (upsert),
`crates/app/src/ui/conversation.rs` + `right_drawer.rs` (tampilan saja).

Kriteria selesai:

- Tidak ada lagi nomor tampil yang berasal dari user-part `@lid`
  (termasuk yang berawalan 62) di daftar chat, header, bubble grup,
  drawer anggota, status, dan kutipan reply.
- Chat 1:1 yang sama tidak dobel antara bentuk LID dan PN setelah
  mapping diketahui; riwayat lama tetap terbaca.
- Kirim/reply/avatar ke chat hasil resolusi tetap bekerja (JID tujuan
  valid menurut whatsmeow).
- Verifikasi live teredaksi: hitungan chat/pengirim per suffix sebelum
  vs sesudah; contoh digit-length saja, tanpa nomor asli.

Cara uji: unit test Go untuk normalisasi + format (LID berawalan 62, LID
biasa, PN, grup, newsletter, AD JID `:device`); test migrasi cache dengan
DB fixture sintetis; demo UI tidak cukup (data demo semua PN); live
read-only: baca overview/statuses/group-info dari engine yang berjalan
dan hitung suffix + panjang digit, jangan kirim pesan uji tanpa izin
pengguna.

## Issue 2 — Nama kontak tampil nomor, bukan nama tersimpan

Gejala: kontak yang tersimpan di HP tampil sebagai deretan angka.

Bukti kode (rantai sebab, bukan satu titik):

1. `resolveChatName` (`main.go:510`) mengembalikan `fallback` lebih dulu
   sebelum melihat kontak tersimpan, selama fallback bukan kosong dan
   tidak berakhiran `@g.us`/`@s.whatsapp.net` (`main.go:511`). Fallback
   berupa digit (nama konversasi history yang sudah berupa nomor/LID,
   atau pushname) lolos dan mengalahkan `FullName` tersimpan. Fallback
   `@lid` juga lolos karena suffix itu tidak ada di daftar tolak.
2. Bila fallback kosong, kontak dicari dengan JID apa adanya
   (`main.go:515`). Untuk chat/pengirim `@lid`, `GetContact(lid)` umumnya
   tidak menemukan `FullName` (kontak tersimpan terindeks PN), lalu
   fungsi mengembalikan user-part mentah sebagai "nama" (`main.go:529`).
3. Nama digit itu lalu terkunci permanen oleh upsert:
   - engine history: `name = CASE WHEN excluded.name != '' THEN ...`
     (`main.go:871`) dan `main.go:960` — nama digit menimpa nama bagus.
   - engine live: nama hanya diganti bila `chats.name = chats.chat_id`
     (`main.go:973`), tetapi nama digit != chat_id, jadi tidak pernah
     terkoreksi walau kontak kemudian tersinkron.
   - storage app: guard yang sama lemah, `excluded.name != excluded.chat_id`
     (`crates/storage/src/lib.rs:417`), jadi nama digit dari engine
     menimpa nama bagus di lokal.
   - overview memanggil `resolveChatName(sr, id, name)` dengan nama
     tersimpan sebagai fallback (`main.go:1476`); karena digit lolos
     guard poin 1, kontak tidak pernah dikonsultasikan lagi. Lingkaran
     tertutup: sekali digit, selamanya digit.
4. Pesan grup: `sender_name`/`sender_phone` dibekukan saat simpan
   (`main.go:908`) dan endpoint messages mengembalikannya apa adanya
   (`main.go:1519`); tidak ada re-resolusi saat baca. UI menampilkan
   `sender_name` lalu `sender_phone` (`conversation.rs:1046`), jadi
   digit beku tampil terus. Hal yang sama untuk status
   (`main.go:1292` hanya re-resolve bila kosong; nama digit tidak kosong).
5. Tidak ada event pembaruan nama: `events.Contact`, `PushName`,
   `BusinessName` tidak ditangani (`main.go:716`); `Pushnames` dan
   `InlineContacts` dari HistorySync diabaikan. Jadi nama yang datang
   belakangan tidak pernah memperbaiki cache.
6. UI tidak punya lapisan kontak sendiri: `Chat.name` dan
   `Message.sender_name` adalah satu-satunya sumber
   (`crates/core/src/models.rs:58,135`); DTO mengisi nama kosong dengan
   `chat_id` mentah (`crates/waha-client/src/dto.rs:77`).

Dugaan akar terkuat: kombinasi (a) LID tidak teresolusi ke PN sehingga
lookup kontak gagal (Issue 1), dan (b) guard nama di tiga lapisan upsert
menganggap digit sebagai nama valid sehingga kesalahan membeku. Memperbaiki
salah satu saja tidak cukup untuk data yang sudah terlanjur tersimpan.

Arah perbaikan (S3, satu paket dengan Issue 1):

- Prioritas nama yang benar: `FullName` tersimpan > `FirstName` >
  `PushName` > `BusinessName` > nomor PN terformat > penanda LID jujur.
  Fallback digit/JID tidak boleh mengalahkan kontak tersimpan.
- Definisikan predikat "nama placeholder" (kosong, sama dengan chat_id,
  digit murni, `+digit`, berakhiran suffix JID) dan pakai konsisten di
  engine + storage: placeholder tidak pernah menimpa nama asli, dan nama
  asli selalu menimpa placeholder.
- Tangani `events.Contact`/`PushName`/`BusinessName` + ingest
  `Pushnames`/`InlineContacts`: perbarui cache dan broadcast event agar
  worker memuat ulang overview.
- Re-resolusi saat baca untuk `sender_name` placeholder di endpoint
  messages/statuses, atau backfill cache; pilih satu dan dokumentasikan.
- Penyembuhan data lama: sapu baris `chats`/`messages` engine + storage
  app yang namanya placeholder dan resolusi ulang.

File terkait: `main.go` (`resolveChatName`, `saveMessage`, overview,
messages, statuses, event handler), `endpoints_f2.go` (anggota grup),
`crates/storage/src/lib.rs:411` (upsert_chat) dan upsert_message,
`crates/waha-client/src/dto.rs:75`, UI hanya verifikasi tampilan.

Kriteria selesai:

- Kontak tersimpan tampil dengan nama tersimpan di daftar chat, header
  percakapan, bubble grup (`~ Nama`), drawer anggota, dan status.
- Kontak tak tersimpan tampil pushname; yang tidak dikenal tampil nomor
  PN asli terformat (bukan LID, bukan digit mentah tanpa `+`).
- Nama yang diperbarui di HP tercermin tanpa restart (event kontak).
- Data lama yang terlanjur digit sembuh setelah upgrade (bukti: hitungan
  baris placeholder sebelum/sesudah, teredaksi).

Cara uji: unit test Go `resolveChatName` (matriks fallback x kontak x
suffix), test upsert storage (placeholder vs nama asli dua arah), fixture
history sintetis berisi `InlineContacts`/`Pushnames`; live read-only:
hitung overview yang namanya digit murni per suffix, sebelum/sesudah.

## Issue 3 — Halaman Arsip/Status/Channel dll belum ter-load

Gejala: membuka Arsip/Status/Channel (dan halaman sejenis) kosong atau
tidak memuat data, padahal di HP ada isinya.

Bukti kode:

- Halaman-halamannya ada dan dirender: Arsip
  (`crates/app/src/ui/archived_view.rs`, dipanggil `app_state.rs:2943`),
  Komunitas (`communities_view.rs`, `app_state.rs:2969`), Status
  (`status_view.rs`, `app_state.rs:2253`), Channel memakai daftar chat
  biasa dengan filter (`chat_list.rs:412,577`). Jadi ini masalah data,
  bukan halaman hilang.
- Pemicu fetch saat ganti tab hanya ada untuk Settings, Status,
  Communities, Calls (`app_state.rs:3419`). Tab Channels dan Archived
  tidak memicu fetch apa pun; keduanya memfilter `self.chats` yang sudah
  ada (`chat_list.rs:576`). Bila chat arsip/channel tidak masuk 200 chat
  pertama, halamannya kosong selamanya.
- Cap 200 di semua lapisan dengan urutan pinned + `last_message_ts DESC`
  (engine `main.go:1464`, storage `lib.rs:492`, worker selalu
  `list_chats(..., 200, 0)`). Chat arsip dan channel yang lama tidak
  aktif secara sistematis terdorong keluar; tidak ada pagination lanjutan
  (offset tidak pernah dipakai worker) dan tidak ada query per halaman
  (arsip/channel) di engine maupun storage.
- Bendera arsip itu sendiri rapuh:
  - Sumber awal hanya `conv.GetArchived()` saat HistorySync
    (`main.go:819`). Perubahan arsip/pin/mute dari HP sesudahnya datang
    sebagai event app-state (`events.Archive/Pin/Mute`) yang tidak
    ditangani engine; capabilities tetap mengklaim `appstate_sync: true`
    (`endpoints_f2.go:94`).
  - Upsert storage memakai `is_archived = MAX(...)`
    (`crates/storage/src/lib.rs:425`), sama untuk pin/channel/favorite/
    lock: sekali 1 tidak pernah kembali 0 dari sync, jadi unarchive dari
    HP tidak tercermin dan chat bisa "hilang" dari daftar utama.
  - Sebaliknya upsert engine jalur history menimpa `is_archived` dari
    snapshot lama (`main.go:873,962`), bisa menghidupkan/mematikan
    bendera tidak konsisten dengan storage app.
- Status: sumbernya hanya cache `status@broadcast` dari HistorySync
  StatusV3 (`main.go:782`) dan pesan live yang kebetulan masuk sebagai
  `events.Message` ber-chat `status@broadcast`. Query tanpa filter umur
  (`main.go:1274`): status >24 jam ikut tampil, dan sebaliknya status
  baru yang tidak melewati history sync bisa tidak muncul sampai sync
  berikutnya. UI mengelompokkan per item, bukan per pengirim
  (`app_state.rs:1378`, `status_view.rs:233`), nama pengirim mengikuti
  masalah Issue 1/2, dan media status di-fetch `thumb_only: true`
  (`app_state.rs:1396`) sehingga viewer bisa hanya punya thumbnail.
  Kegagalan fetch status memang memunculkan banner error
  (`worker.rs:2006`), tetapi hasil kosong ditampilkan sebagai "belum ada
  status" tanpa membedakan "belum sync".
- Channel: satu-satunya sumber adalah `GetSubscribedNewsletters` saat
  Connected (`main.go:480`) yang menyisipkan baris `is_channel = 1`
  dengan `last_message_ts = 0` bila belum ada pesan; baris ts=0 itu
  paling mudah terdorong keluar cap 200. Event `NewsletterJoin/Leave`
  tidak ditangani, jadi channel yang baru diikuti/ditinggalkan tidak
  tercermin sampai reconnect. Pesan channel yang masuk lewat
  `events.Message`/`NewsletterLiveUpdate` juga perlu diverifikasi
  jalurnya (yang kedua tidak ditangani).
- Komunitas: fetch ada (`app_state.rs:3430` -> `worker.rs:2178`), tetapi
  kegagalan hanya jadi `StatusNotice` (`worker.rs:2190`) dan halaman
  tetap menampilkan keadaan kosong yang sama seperti "tidak punya
  komunitas" (`communities_view.rs:116`). Tidak ada state loading/error/
  retry yang membedakan.
- Pola umum: tidak ada state loading per halaman; klik tab langsung
  menampilkan data lama/kosong, sehingga pengguna menyimpulkan "belum
  ter-load". Fetch yang gagal senyap juga ada di jalur lain
  (mis. `LoadStickers` `worker.rs:2031` memakai `if let Ok`).

Dugaan akar terkuat: halaman daftar bergantung pada jendela 200 chat
terbaru tanpa fetch per halaman, ditambah bendera arsip/channel yang
tidak pernah diperbarui dari event app-state/newsletter. Status kosong
kemungkinan besar karena cache status hanya terisi dari HistorySync.

Arah perbaikan (S4; S9 untuk relasi komunitas/channel):

- Fetch per halaman: parameter overview engine (mis. `filter=archived|
  channel|all` + pagination offset yang benar-benar dipakai worker),
  atau endpoint khusus; storage app query per bendera tanpa cap global
  yang sama. Minimal: saat tab Archived/Channels dibuka, worker memuat
  halaman itu dari engine.
- Tangani event `Archive/Pin/Mute/MarkChatAsRead` dan
  `NewsletterJoin/Leave/MuteChange` di engine: perbarui cache +
  broadcast agar UI refresh. Perbaiki semantik MAX di storage agar
  bendera bisa turun, dengan membedakan bendera lokal murni
  (favorite/lock) dari bendera tersinkron (archive/pin/channel).
- Status: filter 24 jam di engine, kelompokkan per pengirim di UI,
  pastikan jalur live status masuk cache, bedakan state
  loading/kosong/error dengan retry.
- Setiap halaman: indikator loading + pesan error yang jujur + tombol
  muat ulang (pola Refresh komunitas yang sudah ada,
  `communities_view.rs:92`).

File terkait: `app_state.rs` (dispatch tab `3419`, render `2938,2253`),
`ui/chat_list.rs`, `ui/archived_view.rs`, `ui/status_view.rs`,
`ui/nav_rail.rs`, `worker.rs` (LoadStatuses/LoadCommunities/list_chats),
`crates/waha-client/src/client.rs` (list_chats/list_statuses),
`crates/storage/src/lib.rs` (list_chats/upsert), `main.go` (overview,
statuses, event handler, syncGroupsAndChannels).

Kriteria selesai:

- Arsip menampilkan semua chat terarsip (bukan hanya yang masuk 200
  teratas), dan unarchive dari HP tercermin.
- Channel menampilkan semua channel yang diikuti, termasuk yang belum
  ada pesan baru; join/leave tercermin tanpa restart.
- Status menampilkan status <24 jam terkelompok per pengirim dengan
  nama benar; status baru muncul tanpa menunggu history sync penuh.
- Setiap halaman membedakan loading / kosong beneran / error + retry.

Cara uji: fixture storage+engine sintetis >200 chat dengan arsip/channel
di ekor urutan; unit test filter/pagination; demo preset layar
Arsip/Status/Channel untuk tampilan; live read-only: hitungan per
bendera/suffix dari overview beberapa offset vs yang tampil di UI
(teredaksi, tanpa nama).

## Issue 4 — Klik kanan: reply / send message / preview foto-video

Gejala: menu klik kanan dan aksi turunannya (balas, kirim pesan, pratinjau
foto/video) belum benar.

Bukti kode per sub-aksi:

Reply (balas pesan):

- Menu konteks bubble ada (`conversation.rs:1747`, chevron hover
  `conversation.rs:1656` membuka popup yang sama), aksi "Balas"
  (`conversation.rs:1805`) mengisi `reply_target` dengan tuple
  `(message_id, sender_jid_atau_nama_tampilan, text)`
  (`conversation.rs:1806`). Bila `sender_jid` kosong (pesan sendiri,
  pesan hasil echo lokal), yang dikirim sebagai `Participant` adalah
  nama tampilan — bukan JID. Di grup dengan pengirim LID, Participant
  adalah JID LID mentah (Issue 1).
- Engine membangun `QuotedMessage` selalu sebagai `Conversation` teks
  (`main.go:1584`), apa pun tipe pesan aslinya. Membalas foto/video/
  stiker/dokumen menghasilkan kutipan teks polos di penerima, bukan
  pratinjau media seperti WhatsApp.
- Quote hilang di sisi pengirim sendiri: echo lokal worker mengisi
  `quoted_id/sender/body = None` (`worker.rs:1457`) dan engine menyimpan
  pesan terkirim tanpa field quoted (`main.go:1602`). Setelah reload,
  bubble sendiri tidak lagi menunjukkan kutipan.
- Teks kutipan yang dikirim adalah `text` bubble yang sudah diproses UI
  (placeholder `[Foto]` dll, `conversation.rs:1034`), bukan body asli;
  untuk media tanpa caption kutipannya harfiah "[Foto]".
- `extractContextQuote` (`main.go:551`) hanya mengenali sebagian tipe
  quoted (conversation/extended/image/video/sticker/document/audio) dan
  membentuk pengirim sebagai `+<user-part>`; quoted stiker/dokumen di
  jalur image/video saja yang membawa context info — cabang sticker,
  video, document, audio di `extractMessageAndMedia` perlu diaudit
  apakah meneruskan `quoted*` (cabang sticker `main.go:641` tidak).

Send message (kirim pesan dari klik kanan):

- Menu klik kanan baris chat (`chat_list.rs:965`) membuka popover opsi
  chat (`overlays.rs:86`); daftar aksinya (`overlays.rs:11`) tidak punya
  "Kirim pesan"/"Buka chat" — pengguna yang klik kanan mengharapkan aksi
  itu tidak menemukannya. Aksi bekerja pada `chat_options_target`
  (`app_state.rs:1995`), jadi setiap aksi baru harus memakai target itu,
  bukan chat terpilih.
- Drawer anggota grup tidak punya aksi kirim pesan ke anggota
  (`right_drawer.rs:564` baris anggota hanya tampilan); WhatsApp Web
  menyediakan "Kirim pesan" dari profil/anggota. Jalur yang ada untuk
  chat baru adalah `StartNewChat` (`worker.rs:73`) + normalisasi nomor
  (`worker.rs:2823`) yang mengasumsikan nomor telepon — untuk anggota
  LID ini salah alamat (Issue 1).
- Klik kanan pada nama pengirim bubble / avatar tidak ada menu sama
  sekali.

Preview foto/video:

- Gambar di bubble tidak bisa diklik: `egui::Image` tanpa Sense
  (`conversation.rs:1465`). Satu-satunya jalan ke viewer adalah menu
  konteks "Unduh / Buka Media" (`conversation.rs:1856`) atau tombol
  "Putar Video" terpisah di bawah thumbnail (`conversation.rs:1479`).
  WhatsApp: klik foto/video langsung membuka viewer.
- Auto-fetch preview dibatasi 12 media terbaru per batch
  (`app_state.rs:1908`) dan `media_requested` tidak pernah dibersihkan
  saat gagal: worker senyap bila `!open_after` dan unduhan/decode gagal
  (`worker.rs:1921,1932`), jadi preview yang gagal sekali tidak pernah
  dicoba lagi selama sesi, tampil sebagai tombol "Muat Gambar/Stiker"
  (`conversation.rs:1501`) atau kosong.
- Thumbnail video bergantung `thumbB64` dari proto; cabang video di
  `extractMessageAndMedia` perlu diverifikasi mengisi `thumbB64`
  (cabang image mengisi, `main.go:623`). Bila kosong, engine mengunduh
  file penuh untuk permintaan thumb (`main.go:1417`) — lambat dan
  decode video sebagai gambar gagal senyap di worker.
- `decode_color_image` (`worker.rs:2803`) men-thumbnail ke 384px dan
  hanya frame pertama untuk gambar animasi; stiker animasi (WebP/Lottie)
  tampil statis. Viewer video bergantung ffmpeg eksternal
  (`media_viewer.rs:155`) dengan pesan error bila tidak ada — perlu
  dipastikan exe final membawa/menemukan ffmpeg atau fallback jujur.
- `MediaFileReady` membuka viewer dari path lokal (`app_state.rs:1579`);
  untuk media yang path-nya di luar root terkelola ada penolakan
  kebijakan keamanan (`worker.rs:1899`) yang bisa terasa sebagai
  "preview tidak jalan" untuk media lama.

Dugaan akar terkuat: reply dan preview dibangun dari data tampilan UI
(nama/placeholder) bukan data pesan asli, dan quote tidak disimpan di
echo lokal; menu klik kanan chat memang belum punya aksi kirim pesan;
preview gagal bersifat permanen per sesi karena tidak ada retry.

Arah perbaikan (S5 menu+reply, S6 preview; keduanya menyentuh
`conversation.rs` — lihat batas wilayah):

- `reply_target` menjadi struct berisi message_id, participant JID
  kanonis (dari engine/DTO, bukan nama), tipe pesan, dan body asli;
  engine membangun `QuotedMessage` sesuai tipe (image/video/sticker/
  document/audio dengan proto aslinya bila tersedia di cache).
- Simpan quoted_* di echo lokal worker dan di `saveMessage` engine saat
  kirim, agar bubble sendiri konsisten setelah reload.
- Tambah aksi "Kirim pesan" di menu klik kanan chat dan di baris
  anggota grup/drawer kontak, memakai JID kanonis anggota.
- Klik foto/video/stiker membuka viewer; tombol putar menjadi overlay
  di atas thumbnail. Kegagalan fetch preview: bersihkan
  `media_requested`, tampilkan state gagal + coba lagi, naikkan/
  paginasi batch auto-fetch mengikuti scroll.
- Audit cabang media `extractMessageAndMedia` untuk `thumbB64` dan
  `quoted*` yang hilang.

File terkait: `ui/conversation.rs` (menu `1747`, media `1410`),
`ui/overlays.rs`, `ui/chat_list.rs:965`, `ui/right_drawer.rs`,
`ui/composer.rs` (reply bar), `ui/media_viewer.rs`, `app_state.rs`
(reply_target, request_missing_media, MediaFileReady), `worker.rs`
(SendMessage echo, FetchMedia), `client.rs` (send_text_with_reply,
download_media), `main.go` (handleSendText, extractMessageAndMedia,
extractContextQuote, media endpoint).

Kriteria selesai:

- Balas teks/foto/video/stiker/dokumen: penerima melihat kutipan dengan
  tipe dan pratinjau yang benar; bubble pengirim tetap berkutip setelah
  restart; participant benar untuk grup PN maupun LID.
- Klik kanan chat dan anggota grup punya "Kirim pesan" yang membuka
  percakapan yang benar (bukan chat terpilih sebelumnya).
- Klik foto/video membuka viewer; preview yang gagal bisa dicoba lagi
  tanpa restart; thumbnail video muncul tanpa mengunduh file penuh.

Cara uji: unit test engine pembangunan ContextInfo per tipe quoted;
test worker echo menyimpan quoted; demo untuk menu/viewer; live: kirim
reply uji hanya ke chat uji yang disetujui pengguna (ini aksi kirim,
bukan read-only), selain itu verifikasi dari cache teredaksi.

## Issue 5 — Stiker belum tersinkron semua

Gejala: drawer stiker hanya berisi sebagian stiker yang ada di HP.

Bukti kode:

- Satu-satunya sumber stiker adalah stiker yang pernah lewat sebagai
  pesan: live (`main.go:754` unduh async) dan history sync dengan cap
  40 per batch (`main.go:858`). `RecentStickers` dan `FavoriteStickers`
  dari HistorySync — sumber resmi stiker recent/favorit akun — diabaikan
  engine, begitu juga app-state `favoriteSticker`/`removeRecentSticker`.
  Stiker yang belum pernah dikirim/diterima di sesi ini tidak akan ada.
- Semua stiker hasil unduhan ditandai `is_favorite = 1`
  (`main.go:1085`), jadi pembedaan favorit/recent tidak bermakna; tidak
  ada metadata pack, urutan pakai terakhir, atau kategori.
- Rantai cap berlapis: endpoint `LIMIT 60` tanpa filter sesi dan tanpa
  pagination (`main.go:1366`), worker mengambil 40 pertama dan mengunduh
  sekuensial satu per satu (`worker.rs:2033`), kegagalan unduh/decode
  senyap (`if let Ok`), tidak ada event error/loading ke UI. Drawer
  menampilkan hitungan hasil decode saja (`conversation.rs:2000`),
  sehingga pengguna tidak tahu ada yang hilang di tengah.
- Stiker animasi: decode hanya frame pertama (`worker.rs:2803`);
  `IsLottie` dari metadata tidak ditangani. Kirim stiker per hash ada
  (`SendStickerByHash`, `worker.rs:103`; drawer `conversation.rs:2056`),
  impor file manual juga ada (`conversation.rs:2012`), tetapi keduanya
  tidak menambah sinkronisasi akun.
- Tabel `stickers` engine berkunci `sha256` global lintas sesi
  (`main.go:287`); endpoint tidak memfilter `session_name`, jadi
  multi-akun bisa tercampur.

Dugaan akar terkuat: sinkronisasi stiker akun (recent + favorit dari
HistorySync/app-state) belum diimplementasikan; yang ada hanya panen
stiker dari pesan dengan cap kecil di tiga lapisan.

Arah perbaikan (S7):

- Ingest `RecentStickers` + `FavoriteStickers` saat HistorySync:
  unduh dari `DirectPath`/URL+MediaKey (bangun downloadable dari
  `StickerMetadata`), simpan dengan flag favorit/recent dan
  `LastStickerSentTS` untuk urutan. Tangani app-state favorit bila
  whatsmeow mengeksposnya; bila tidak, dokumentasikan batasnya.
- Naikkan/hilangkan cap: pagination endpoint stiker + filter sesi,
  worker unduh paralel terbatas dengan progres, kegagalan dilaporkan
  (jumlah gagal) bukan senyap.
- Drawer: tab Recent/Favorit (dan pack bila metadata tersedia), stiker
  animasi minimal tampil frame representatif dengan penanda; putar
  animasi bila layak di egui.
- Dedupe per hash tetap, tetapi relasi sesi dicatat.

File terkait: `main.go` (HistorySync, downloadAndStoreMedia, endpoint
stickers, handleServeSticker), `crates/waha-client/src/client.rs:504`
(list/download sticker), `dto.rs:191` (StickerDto), `worker.rs:2021`
(LoadStickers), `app_state.rs:1638` (StickersLoaded),
`ui/conversation.rs:1988` (drawer).

Kriteria selesai:

- Stiker recent + favorit dari HP muncul di drawer tanpa harus pernah
  dikirim/diterima lewat WahaDesk, dengan urutan dan flag yang masuk
  akal; jumlahnya cocok dengan hitungan metadata history (teredaksi:
  hitungan saja).
- Tidak ada cap diam-diam 40/60; kegagalan unduh terlihat dan bisa
  di-refresh.
- Kirim stiker dari drawer tetap bekerja untuk stiker hasil sync baru.

Cara uji: fixture HistorySync sintetis berisi StickerMetadata;
unit test ingest + endpoint pagination; live read-only: bandingkan
hitungan `RecentStickers`/`FavoriteStickers` (dari log hitungan engine,
tanpa isi) vs baris tabel stickers vs yang tampil di drawer.

## Issue 6 — Emoji bukan emoji resmi WhatsApp

Gejala: emoji tampil dengan gaya Microsoft (Segoe), bukan gaya WhatsApp,
dan pilihan emoji sangat terbatas.

Bukti kode:

- Render emoji adalah teks biasa dengan fallback font OS:
  `theme.rs:232` memuat `seguiemj.ttf` (Segoe UI Emoji) di Windows dan
  Noto Color Emoji di Linux, di belakang Inter. Tidak ada aset emoji
  WhatsApp di repo: `crates/app/assets/` hanya berisi font Inter.
- Picker hanya 16 emoji cepat (`QUICK_EMOJIS`, `ui/composer.rs:25`)
  dalam satu tray (`composer.rs:105`); tidak ada kategori, pencarian,
  skin tone, recent, atau sinkronisasi `recent_emoji_weights_action`.
  Reaksi cepat 6 emoji (`conversation.rs:1751`).
- Karena render berbasis font teks egui, sekuens ZWJ/skin-tone/flag
  berisiko tampil terurai; ukuran/baseline emoji mengikuti font, bukan
  sprite seperti WhatsApp Web.

Catatan penting: set emoji WhatsApp adalah aset proprietary Meta.
Menyalin sprite resmi dari WhatsApp Web/APK ke produk ini adalah masalah
lisensi; brief ini tidak mengarahkan itu. Pilihan yang sah:

1. Bundel set emoji open-source bergaya mirip (mis. Twemoji CC-BY 4.0
   atau Noto Emoji OFL) sebagai sprite/atlas, render sebagai gambar di
   picker, bubble, reaksi, dan status — hasil visual konsisten lintas
   OS dan jauh lebih dekat ke WhatsApp daripada Segoe, dengan atribusi
   lisensi yang benar.
2. Bila pengguna/koordinator memutuskan mengejar aset resmi, itu
   keputusan lisensi terpisah di luar audit ini; S8 menyiapkan jalur
   render sprite agar set apa pun bisa dipasang.

Dugaan akar: memang belum ada sistem emoji sama sekali selain fallback
font OS + 16 emoji hardcode.

Arah perbaikan (S8):

- Pipeline aset: unduh/pin versi set emoji pilihan, generate atlas +
  indeks codepoint->rect saat build atau commit aset hasil generate
  dengan lisensi; catat atribusi di repo.
- Render: parser teks pesan yang mengenali sekuens emoji (termasuk ZWJ,
  skin tone, variation selector) dan menggambar sprite inline dengan
  ukuran/baseline WhatsApp; fallback teks untuk yang tidak dikenal.
  Titik render: bubble (`message_bubble.rs`, `conversation.rs`),
  reaksi, picker, status, daftar chat preview.
- Picker penuh: kategori, pencarian nama, skin tone, recent lokal
  (dan baca `recent_emoji_weights_action` bila engine meneruskannya).
- Kinerja: atlas satu tekstur, cache galley yang sudah ada tidak boleh
  regresi (lihat pengukuran bubble di `conversation.rs:1117`).

File terkait: `crates/app/src/theme.rs:199` (font), `ui/composer.rs`
(picker), `ui/conversation.rs` (reaksi, teks bubble),
`ui/message_bubble.rs`, `crates/app/assets/`, `Cargo.toml` app bila
perlu dependensi data emoji.

Kriteria selesai:

- Emoji di bubble/picker/reaksi/status tampil satu gaya konsisten
  (bukan Segoe), termasuk ZWJ dan skin tone utuh satu glyph.
- Picker punya kategori + cari + recent; 16 emoji cepat bukan lagi
  satu-satunya pilihan.
- Lisensi/atribusi aset tercatat; ukuran exe dan waktu start tidak
  regresi berarti (ukur dan laporkan).

Cara uji: demo dengan pesan berisi matriks emoji (ZWJ, skin tone, flag,
keycap); screenshot banding sebelum/sesudah; unit test parser sekuens;
cek lisensi file aset.

## Issue 7 — Grup ter-assign ke channel/komunitas belum tampil

Gejala: grup yang sudah dimasukkan ke komunitas (pengguna menyebutnya
channel) tidak muncul di halaman komunitas/channel. Brief ini mencakup
dua tafsir: (a) subgrup komunitas, (b) channel `@newsletter` yang
terkait grup/komunitas.

Bukti kode:

- Engine komunitas hanya dibangun dari `GetJoinedGroups`
  (`endpoints_f2.go:223`): komunitas dikenali dari `g.IsParent`,
  subgrup dari `g.LinkedParentJID` (`endpoints_f2.go:243,252`).
  Subgrup yang tidak diikuti diambil lewat `GetSubGroups` per komunitas
  (`endpoints_f2.go:271`), dengan satu context timeout 15 detik untuk
  seluruh handler (`endpoints_f2.go:221`) — banyak komunitas/grup bisa
  membuat panggilan akhir timeout dan daftar terpotong senyap
  (`if serr == nil`).
- Grup pengumuman (default subgroup) dikeluarkan dari `joined_subgroups`
  dan hanya tampil sebagai baris Pengumuman (`endpoints_f2.go:260`,
  `communities_view.rs:295`); bila `announcement_jid` kosong tetapi grup
  pengumuman ada sebagai chat biasa, ia tidak tampil di detail komunitas.
- Nama subgrup di UI diambil dari `self.chats` (`communities_view.rs:406`);
  subgrup yang tidak masuk jendela 200 chat tampil sebagai JID mentah
  (`communities_view.rs:410`) — terlihat seperti "tidak ter-load".
  Sebaliknya daftar komunitas sendiri tidak bergantung chats, jadi
  komunitas kosong di UI berarti endpoint mengembalikan kosong/gagal
  (dan kegagalan hanya jadi StatusNotice, `worker.rs:2190`).
- Relasi grup->komunitas tidak disimpan di mana pun secara persisten:
  tabel `chats` engine tidak punya kolom komunitas (`main.go:256`),
  overview DTO tidak membawa `community_jid` (`dto.rs:51`), dan
  `Chat.community_jid` lokal hanya terisi setelah pengguna membuka info
  grup itu (`worker.rs:2156` update_chat_group_metadata). Akibatnya
  daftar chat tidak bisa mengelompokkan/menandai grup komunitas, dan
  halaman Komunitas bergantung penuh pada satu fetch live yang rapuh.
- Tafsir (b): tidak ada model relasi channel<->grup/komunitas sama
  sekali. Channel hanya baris chat `is_channel` dari
  `GetSubscribedNewsletters` (`main.go:480`); tidak ada field parent/
  linked untuk newsletter di engine, DTO, storage, maupun UI. Bila
  WhatsApp mengaitkan channel ke komunitas, data itu saat ini dibuang.
- `syncGroupsAndChannels` (`main.go:460`) menyisipkan semua grup dan
  newsletter sebagai chat datar tanpa relasi, dan hanya berjalan saat
  Connected; perubahan keanggotaan sesudahnya (event `GroupInfo`,
  `NewsletterJoin/Leave`) tidak ditangani.

Dugaan akar terkuat: relasi komunitas hanya hidup di satu endpoint live
tanpa persistensi dan tanpa nama subgrup, sehingga cap 200 + timeout +
kegagalan senyap membuatnya tampak hilang; relasi channel memang belum
dimodelkan.

Arah perbaikan (S9, berkoordinasi dengan S4 untuk halaman):

- Persist relasi: kolom `community_jid` (+ nama) di cache engine dan
  overview DTO aditif; isi dari `GetJoinedGroups`/`LinkedParentJID`
  saat sync dan dari event `GroupInfo`; storage app sudah punya kolomnya
  (`lib.rs:431`) tinggal dialiri.
- Endpoint komunitas mengembalikan nama subgrup + pengumuman secara
  eksplisit (bukan hanya JID), timeout per komunitas, dan error parsial
  dilaporkan; UI membedakan loading/kosong/error.
- Verifikasi tafsir (b) dari data whatsmeow newsletter metadata yang
  tersedia; bila relasi channel-komunitas ada di metadata, modelkan;
  bila tidak ada di protokol, nyatakan jujur di UI/dokumen, jangan
  mengarang.
- Tangani `NewsletterJoin/Leave` dan perubahan grup agar daftar
  channel/komunitas segar tanpa reconnect.

File terkait: `endpoints_f2.go:141,216` (group info, communities),
`main.go:460` (syncGroupsAndChannels), `crates/waha-client/src/client.rs:695,717`,
`dto.rs`, `crates/core/src/models.rs:181,194`, `worker.rs:2144,2178`,
`ui/communities_view.rs`, `ui/chat_list.rs` (tab Channels),
`crates/storage/src/lib.rs` (community_jid).

Kriteria selesai:

- Semua komunitas yang diikuti tampil dengan subgrup yang diikuti +
  pengumuman, bernama benar walau subgrup di luar 200 chat teratas.
- Grup komunitas teridentifikasi sebagai anggota komunitas di daftar
  chat/drawer tanpa harus membuka info grup dulu.
- Channel yang diikuti tampil semua; relasi channel-komunitas tampil
  bila protokol menyediakannya, atau dinyatakan tidak tersedia secara
  jujur.
- Kegagalan fetch komunitas/channel terlihat sebagai error + retry,
  bukan kosong.

Cara uji: fixture GetJoinedGroups sintetis (parent, subgrup, pengumuman,
subgrup belum diikuti); unit test pembangunan komunitas; demo komunitas;
live read-only: hitungan komunitas/subgrup/channel dari endpoint vs UI
(teredaksi, tanpa nama/JID asli).

## Issue 8 — Audit mendetail + exe final

Yang sudah ada: matriks audit FigCraft `docs/FEATURE_AUDIT_FIGCRAFT.md`
(2026-12-12) dan perbaikan kritisnya sudah masuk @ `93214a0`. Brief ini
adalah audit lanjutan khusus issue live; S10 menutupnya dengan:

1. Checklist regresi per issue 1–7 (kriteria selesai di atas) dengan
   bukti: test otomatis, screenshot demo, hitungan live teredaksi.
2. `cargo test --workspace` dan `go test ./...` di engine hijau;
   catat jumlah test. Di RADS, proxy cargo rustup pernah 0-byte;
   gunakan cargo toolchain langsung bila `cargo` gagal aneh, dan
   verifikasi sebelum build.
3. Build release lewat `scripts/build-release.ps1` (Rust release +
   engine Go + staging + SHA256SUMS; installer Inno Setup hanya bila
   `iscc.exe` ada). Exe final harus satu paket dengan
   `wahadesk-engine.exe` di sampingnya (embedded engine dicari di
   samping exe, `embedded_engine.rs:152`).
4. Smoke test exe final: start, login sesi tersimpan, buka tiap tab
   (Chats/Status/Channels/Communities/Archived/Calls/Settings), buka
   chat grup + 1:1 + channel, reply, preview media, drawer stiker/
   emoji. Tanpa mengirim pesan ke kontak asli kecuali chat uji yang
   disetujui pengguna.
5. Perbarui `docs/FEATURE_AUDIT_FIGCRAFT.md` atau buat catatan rilis
   yang menyatakan dengan jujur sisa keterbatasan (mis. lisensi emoji
   resmi, relasi channel bila protokol tidak menyediakan).
6. Merge branch ke `main` dan penempatan exe final hanya atas instruksi
   koordinator/pengguna; S10 menyiapkan, tidak memutuskan sendiri.

Kriteria selesai: semua kriteria issue 1–7 terverifikasi atau dinyatakan
terbuka dengan alasan; exe + engine + SHA256SUMS terbit di staging;
laporan akhir berisi hash commit, ukuran/hash exe, dan sisa risiko.

## Wilayah subagent S3–S10 dan batas file

Prinsip: satu file satu pemilik pada satu waktu. File bersama
(`main.go`, `app_state.rs`, `conversation.rs`, `worker.rs`) dibagi per
wilayah fungsi di bawah; perubahan di luar wilayah harus lewat
koordinator. Semua bekerja di worktree `wahadesk-livefix`, branch
`fix/live-issues-audit`; jangan sentuh worktree polish dan jangan ubah
checkout `main`. Commit kecil per subagent dengan awalan issue, mis.
`fix(engine): ... (issue 1)`.

| Subagent | Issue | Wilayah utama | Boleh menyentuh | Jangan sentuh |
|---|---|---|---|---|
| S3 | 1+2 identitas & nama | `main.go`: event/history ingest, `resolveChatName`, `formatPhoneFromJID`, overview/messages/statuses re-resolusi; `endpoints_f2.go` anggota grup | `dto.rs` field aditif, `storage/lib.rs` guard nama, test Go | UI selain verifikasi; endpoint komunitas/stiker |
| S4 | 3 halaman ter-load | `app_state.rs` dispatch tab + state loading/error, `chat_list.rs`, `archived_view.rs`, `status_view.rs`, `nav_rail.rs` | `worker.rs` fetch halaman, `client.rs` parameter overview/status, `storage/lib.rs` query per bendera, `main.go` overview/statuses + event archive/pin/mute | `communities_view.rs` (S9), drawer stiker/emoji |
| S5 | 4 menu + reply + kirim pesan | `conversation.rs` menu konteks, `overlays.rs`, `chat_list.rs` menu klik kanan, `right_drawer.rs` aksi anggota, `composer.rs` reply bar | `app_state.rs` reply_target, `worker.rs` echo kirim, `client.rs` send reply, `main.go` handleSendText + extractContextQuote | render media/preview di `conversation.rs` (S6), `media_viewer.rs` |
| S6 | 4 preview foto/video | `conversation.rs` blok media, `media_viewer.rs`, `media_hub.rs` seperlunya | `app_state.rs` request_missing_media, `worker.rs` FetchMedia/decode, `main.go` media endpoint + thumb cabang video | menu konteks/reply (S5), drawer stiker |
| S7 | 5 stiker sync | `main.go` ingest Recent/FavoriteStickers + endpoint stickers, `worker.rs` LoadStickers, drawer stiker di `conversation.rs` | `client.rs`/`dto.rs` stiker, `app_state.rs` StickersLoaded | menu/media bubble, emoji picker |
| S8 | 6 emoji | `theme.rs` font, `composer.rs` picker, aset `crates/app/assets/`, parser/render emoji baru | `message_bubble.rs`, titik render reaksi/status/preview seperlunya | logika kirim/reply, drawer stiker |
| S9 | 7 komunitas/channel/grup | `endpoints_f2.go` communities/group info, `main.go` syncGroupsAndChannels + event newsletter/grup, `communities_view.rs` | `dto.rs`/`client.rs` komunitas, `models.rs`, `worker.rs` LoadCommunities/group metadata, tab Channels di `chat_list.rs` | halaman Arsip/Status (S4), identitas/nama (S3) |
| S10 | 8 integrasi + exe final | test menyeluruh, `scripts/build-release.ps1` bila perlu, dokumen rilis/audit | perbaikan kecil lintas file hanya untuk membuat build/test hijau, dicatat eksplisit | fitur baru; keputusan merge/rilis |

Titik konflik yang diketahui dan urutan aman:

1. `main.go` disentuh S3, S4, S5, S6, S7, S9. Urutan merge disarankan:
   S3 dulu (identitas mengubah JID/nama yang dipakai semua), lalu S9 dan
   S7 (endpoint/ingest terpisah), lalu S4 (overview/status/event),
   terakhir S5/S6. Setiap subagent rebase ke hasil merge sebelumnya
   sebelum commit final.
2. `conversation.rs` disentuh S5 (menu), S6 (media), S7 (drawer stiker),
   S8 (render emoji). Batas baris saat brief ditulis: media
   ±1410–1570, menu ±1650–1900, drawer stiker ±1988–2070, reaksi di
   dalam menu. Kerjakan berurutan S6 -> S5 -> S7 -> S8 atau pisahkan
   commit per wilayah agar konflik mudah diselesaikan.
3. `app_state.rs` disentuh S4 (tab/state), S5 (reply), S6 (media
   request), S7 (stickers loaded). Hindari refactor besar; tambah field
   state di dekat field sejenis.
4. `worker.rs` disentuh S4/S5/S6/S7/S9 per handler `AppCommand` masing-
   masing; enum `AppCommand`/`AppEvent` (`worker.rs:31,315`) adalah
   titik temu — tambah varian, jangan ubah varian milik subagent lain.
5. `dto.rs`/`client.rs`/`storage/lib.rs`: perubahan aditif dan guard
   saja; perubahan skema storage/engine harus menyertakan migrasi
   idempoten (pola `ALTER TABLE` di `main.go:300`) dan test upgrade
   dari DB lama.

Ketergantungan antar-issue:

- Issue 2 bergantung Issue 1 (nama benar butuh PN teresolusi): satu
  subagent S3, jangan dipecah.
- Issue 3 dan 7 berbagi cap 200 dan fetch halaman: S4 memiliki
  mekanisme pagination/filter, S9 memakai mekanisme itu untuk
  komunitas/channel.
- Issue 4 reply participant bergantung identitas S3; S5 boleh mulai
  dari struktur reply, tetapi verifikasi akhir setelah S3 merge.
- Issue 5 dan 6 sama-sama drawer composer; S7 dan S8 koordinasi tata
  letak tab Emoji/Stiker agar tidak saling menimpa.
- Issue 8 / S10 mulai setelah S3–S9 merge; smoke test live terakhir
  memakai exe hasil build S10.

Verifikasi live bersama (read-only, teredaksi): satu sesi pengambilan
hitungan saja untuk semua subagent — per suffix JID, panjang digit,
hitungan per bendera arsip/channel, hitungan status <24 jam, hitungan
stiker recent/favorit, hitungan komunitas/subgrup. Jangan menyalin
nomor, nama kontak, nama grup/komunitas/channel, atau isi pesan ke
dokumen/laporan mana pun.
