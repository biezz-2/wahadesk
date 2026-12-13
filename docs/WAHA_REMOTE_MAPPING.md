# Pemetaan WAHA Remote (WAHA resmi) vs Engine Tertanam

Tanggal audit: 2026-12-13. Sumber resmi: dokumentasi WAHA di
`waha.devlike.pro/docs/how-to/` (sessions, chats, send-messages, presence,
groups, channels, status, contacts, events, security). Tidak ada akun WAHA
live yang dihubungi; verifikasi memakai mock HTTP lokal
(`crates/waha-client/tests/remote_waha_mock.rs`).

## Prinsip

- `WahaClient` kini menyimpan `BackendKind`: `Embedded` (engine Go
  whatsmeow kustom WahaDesk) atau `WahaOfficial` (WAHA asli, baik Remote
  HTTPS maupun Local 127.0.0.1). Worker menentukan dari instance:
  `embedded-local` = Embedded, instance lain = WahaOfficial. Sebelumnya
  mode dibuang setelah validasi URL sehingga hampir semua operasi remote
  menembak endpoint kustom engine tertanam dan gagal 404.
- Base URL: path base (mis. reverse-proxy `https://host/waha`) dipertahankan
  oleh `build_url`; semua segmen ditambahkan di belakangnya.
- Auth: header `X-Api-Key` untuk semua HTTP (resmi). WebSocket resmi hanya
  terdokumentasi memakai query `x-api-key`; untuk backend resmi worker
  memaksa `WsAuthMode::QueryParam`, embedded tetap header.
- Error WAHA resmi berbentuk `{"message": "...", "statusCode": 4xx}` atau
  `{"message": [...], "error": "Bad Request"}`; parser error client membaca
  `message` (string/array) lalu `error` (bentuk engine tertanam).
- Fitur yang WAHA resmi tidak dukung mengembalikan
  `WahaClientError::Unsupported` dengan pesan jujur per fitur, bukan 404
  mentah dan bukan sukses palsu.
- Encoding chatId/messageId (`@` -> `%40`) dikerjakan pekerja lain; client
  mengikuti pola path existing (`path_segments_mut().push(...)`, yang saat
  ini tidak meng-encode `@`). Titik yang perlu encoding tercatat di bawah.

## Tabel operasi

Legenda: **Sama** = endpoint sama di kedua backend; **Adapter** = endpoint
resmi berbeda/payload-respons berbeda, dipetakan di client; **Embedded-only**
= tidak ada di WAHA resmi; **Remote-only** = baru di WAHA resmi.

| Operasi client | Embedded (kustom) | WAHA resmi | Status |
|---|---|---|---|
| `list_sessions(all)` | `GET /api/sessions` | `GET /api/sessions?all=true` | Sama; `engine:{engine}`, `me:{id,pushName}` sudah diurai |
| `create_session` | `POST /api/sessions {name}` | `POST /api/sessions {name}` (create+start) | Sama |
| `start_session` (baru) | `POST /api/sessions/{s}/start` | `POST /api/sessions/{s}/start` | Sama |
| `logout_session` | `POST /api/sessions/{s}/logout` | `POST /api/sessions/{s}/logout` | Sama |
| `delete_session` | `DELETE /api/sessions/{s}` | `DELETE /api/sessions/{s}` | Sama |
| `get_qr` | `GET /api/{s}/auth/qr?format=raw` -> `{value}` | sama | Sama |
| `request_pairing_code` (baru) | tidak ada | `POST /api/{s}/auth/request-code {phoneNumber}` -> `{code}` | Remote-only; embedded = Unsupported jujur |
| `list_chats_page` (overview) | `GET /api/{s}/chats/overview?limit&offset&filter` (filter kustom) | `GET /api/{s}/chats/overview?limit&offset` (tanpa filter) | Adapter: `filter=channel` -> `GET /api/{s}/channels`; `filter=archived` -> overview dipaginasi + saring `archived` dari `_chat`; field `unreadCount/archived/pinned/mutedUntil` dibaca dari `_chat` bila top-level absen |
| `list_messages` | `GET /api/{s}/chats/{chatId}/messages?limit&filter.timestamp.gte` | sama + `downloadMedia=true` | Adapter respons: `participant`, `replyTo{id,participant,body}`, `media{url,mimetype,filename}`, `hasMedia`, `_data.notifyName/pushName/type` dipetakan ke domain; `media_ref` = `media.url` |
| `download_avatar` | `GET /api/{s}/avatar/{chatId}` (biner) | `GET /api/{s}/chats/{chatId}/picture` -> `{url}` lalu unduh URL | Adapter; `url:null` = error jujur "tidak ada foto profil" |
| `download_media` | `GET /api/{s}/media/{messageId}?thumb=1` | tidak ada endpoint per-messageId | Adapter: `GET /api/{s}/chats/all/messages/{messageId}?downloadMedia=true` -> `media.url`, lalu unduh file (`/api/files/...`) dengan `X-Api-Key`; thumbnail tidak tersedia (Unsupported bila `thumb_only`, worker menampilkan placeholder) |
| `list_statuses_page` | `GET /api/{s}/statuses?limit&offset` (kustom) | tidak ada API daftar status | Embedded-only; remote = Unsupported (status masuk hanya via event `message.any` dari `status@broadcast`) |
| `post_status` teks | `POST /api/{s}/statuses {kind:"text",text,background_hex}` | `POST /api/{s}/status/text {text,backgroundColor,font}` | Adapter |
| `post_status` media | `POST /api/{s}/statuses {kind:"media",...}` | `POST /api/{s}/status/image|video {file:{mimetype,filename,data},caption}` | Adapter; audio/voice status resmi ada (`status/voice`) tetapi payload domain belum membedakan voice |
| Stiker: `list_stickers*`, `refresh_stickers`, `download_sticker` | `GET/POST /api/{s}/stickers[/refresh]`, `GET /api/stickers/{sha256}` (kustom) | tidak ada API perpustakaan stiker | Embedded-only; remote = Unsupported. Mengirim stiker tetap bisa via `sendSticker` |
| `send_text_with_reply` | `POST /api/sendText {session,chatId,text,replyToId,replyToSender,...}` (kutipan terstruktur kustom) | `POST /api/sendText {session,chatId,text,reply_to}` | Adapter: remote hanya `reply_to` = id pesan penuh; field kutipan kustom tidak dikirim |
| `send_media` image/video/gif/voice/audio/sticker/document | `POST /api/sendMedia {session,chatId,kind,filename,mimetype,dataBase64,caption}` (kustom) | `POST /api/sendImage|sendVideo|sendVoice|sendSticker|sendFile {session,chatId,file:{mimetype,filename,data},caption}` | Adapter per kind; gif -> `sendVideo` (mp4) / `sendImage` (gif); audio non-voice -> `sendFile`; voice -> `sendVoice` (+`convert:true` bila bukan ogg/opus) |
| `send_reaction` | `POST /api/react {emoji,senderJid}` (kustom) | `PUT /api/reaction {session,messageId,reaction}` | Adapter (sudah ada, kini juga dari BackendKind) |
| `set_own_presence` | tidak ada di engine tertanam (404 ditelan pemanggil) | `POST /api/{s}/presence {presence}` | Sama path; embedded belum mengimplementasikan |
| `subscribe_presence` / `get_presence` | tidak ada di engine tertanam | `POST/GET /api/{s}/presence/{chatId}[/subscribe]` | Sama path; parser respons resmi `{id,presences[]}` sudah ada |
| `set_typing` | tidak ada di engine tertanam | `POST /api/startTyping|stopTyping {session,chatId}` | Sama path |
| `set_chat_archived_remote` | tidak ada (embedded via appstate `/state`) | `POST /api/{s}/chats/{chatId}/archive|unarchive` | Resmi; catatan: engine GOWS tidak mendukung archive (capability `archive_remote=false` untuk GOWS) |
| `delete_message_for_everyone` | tidak ada di engine tertanam | `DELETE /api/{s}/chats/{chatId}/messages/{messageId}` | Sama path |
| `mark_chat_read` | tidak ada (embedded via appstate `mark_read`) | `POST /api/{s}/chats/{chatId}/messages/read {}` | Sama path |
| `sync_chat_state` archive/star/mark-read | `POST /api/{s}/chats/{chatId}/state {action}` (kustom appstate) | archive endpoint resmi; `PUT /api/star {session,chatId,messageId,star}` (bukan GOWS); read/unread endpoint resmi | Adapter |
| `sync_chat_state` pin/mute/favorite/lock | appstate kustom (pin/mute; favorite/lock lokal) | tidak ada API pin/mute chat | Embedded-only; remote = `Ok(false)` lokal saja + banner jujur (sudah ada di worker) |
| `get_group_info` | `GET /api/{s}/groups/{jid}/info` (kustom, snake_case) | `GET /api/{s}/groups/{groupId}` | Adapter respons: `id/subject|name/description/participants[{id,admin|isAdmin|role}]` -> `GroupMetadata`; relasi komunitas tidak tersedia di WAHA resmi (`community_jid=None`) |
| `leave_group` | `POST /api/{s}/groups/{jid}/leave` | `POST /api/{s}/groups/{groupId}/leave` | Sama (sebelumnya backend melarang remote secara keliru) |
| `list_communities` | `GET /api/{s}/communities` (kustom) | tidak ada API komunitas | Embedded-only; remote = Unsupported jujur (bukan daftar kosong palsu dari backend) |
| Kontak (baru): `list_contacts`, `get_contact`, `contact_profile_picture` | tidak ada | `GET /api/contacts/all?session=`, `GET /api/contacts?contactId=&session=`, `GET /api/contacts/profile-picture?contactId=&session=` | Remote-only; embedded = Unsupported |
| Saluran (baru): `list_channels` | via overview `filter=channel` | `GET /api/{s}/channels` | Adapter ke `Chat{is_channel:true}` |
| `fetch_capabilities` | `GET /api/capabilities` (kustom) | tidak ada endpoint capabilities | Adapter probe nyata: `GET /api/sessions?all=true` -> nama engine (WEBJS/WPP/NOWEB/GOWS) -> capability per tabel fitur docs; probe gagal = terbatas (`remote_waha=true`, fitur lain false), bukan klaim optimistis |
| WebSocket `/ws` | `/ws?session=*&events=...`, auth header/query | `/ws?session=*&events=...&x-api-key=...` | Adapter auth query untuk resmi; event resmi: `message`, `message.any`, `message.edited`, `message.revoked`, `message.ack`, `message.reaction`, `presence.update`, `chat.archive` (WEBJS saja), `session.status`, `group.v2.*`; event kustom embedded (`chat.state`, `status.updated`, `channel.updated`, `stickers.updated`) tidak ada di WAHA resmi |

## Capability per engine WAHA resmi

Dari tabel fitur docs (2026-12-13):

- Semua engine: sesi/QR/pairing, chats overview, messages, sendText/media/
  sticker/voice, reaction, presence subscribe/get, typing, read messages,
  delete/edit message, groups (list/get/leave/participants), channels list,
  status post (text/image/voice/video), contacts list/get/profile-picture.
- Archive/unarchive chat: WEBJS, WPP, NOWEB — **bukan GOWS**.
- Star message: WEBJS, WPP, NOWEB — **bukan GOWS**.
- `chat.archive` event: WEBJS saja; engine lain tidak memberi tahu perubahan
  arsip dari perangkat lain.
- NOWEB: chats/contacts/messages butuh Store aktif di server; tanpa itu
  endpoint mengembalikan error/kosong dari server (bukan client yang
  menebak).
- Tidak ada di WAHA resmi (semua engine): daftar status, perpustakaan
  stiker tersinkron, komunitas, pin/mute chat, appstate sync, label sync
  WahaDesk (label WAHA ada sebagian di NOWEB/GOWS tetapi belum dipetakan),
  panggilan VoIP, thumbnail media per pesan.

`EngineCapabilities` membawa field baru: `status_list`, `sticker_sync`,
`channels`, `contacts`, `star_sync`, `engine_name`, `server_version`
(serde default agar payload lama tetap terurai).

## Titik encoding chatId/messageId (pekerja encoding)

Semua segmen path yang memuat chatId/messageId/groupId saat ini diteruskan
apa adanya oleh `build_url` (`path_segments_mut().push`). WAHA resmi
meminta `@` di-escape `%40` pada path (docs chats/groups/channels).
Titiknya: `list_messages`, `download_avatar` (picture), `download_media`
(messageId), `subscribe_presence`, `get_presence`,
`set_chat_archived_remote`, `delete_message_for_everyone`,
`mark_chat_read`, `get_group_info`, `leave_group`, `sync_chat_state`
(embedded `/state`), dan query `contactId` pada kontak (query sudah
di-encode `query_pairs_mut`). Perilaku mock test saat ini mengassert path
tanpa encoding mengikuti pola existing.

## Batas yang disengaja

- `download_media` remote memakai `chats/all/messages/{id}` (GOWS/NOWEB
  terdokumentasi; WEBJS/WPP mungkin menolak `all` — error server diteruskan
  jujur). Alternatif yang lebih umum adalah menyimpan `media.url` dari
  payload pesan; domain `media_ref` kini menyimpan URL itu, tetapi worker
  FetchMedia belum meneruskannya ke client (di luar wilayah pemetaan).
- Avatar remote mengunduh URL gambar dari respons picture (host WhatsApp
  CDN atau WAHA); client memvalidasi skema http/https dan batas ukuran,
  tanpa header API key ke host lain selain base URL WAHA.
- Status media remote: caption untuk video status resmi tidak
  terdokumentasi (ada `backgroundColor`); caption dikirim apa adanya untuk
  image, dan untuk video dikirim juga (server boleh mengabaikan).
