# Operasi Pesan WahaDesk

Dokumen ini mencatat API dan batas jujur fitur operasi pesan. Tidak ada
fitur di sini yang diuji ke akun/kontak asli; verifikasi hanya unit test,
mock HTTP, dan fixture demo.

## Ringkasan per fitur

| Fitur | WAHA Remote (resmi) | Engine embedded (whatsmeow) | Batas jujur |
| --- | --- | --- | --- |
| Edit pesan | `PUT /api/{session}/chats/{chatId}/messages/{messageId}` `{text}` | `SendMessage(BuildEdit(chat, id, msg))` via route yang sama | Hanya teks sendiri, belum dihapus, id nyata (bukan `local-*`), maksimal 15 menit. Event `message.edited`: `editedMessageId` = id asli, `body` = teks baru, `id` = id aksi (di-dedupe). |
| Hapus untuk semua | `DELETE /api/{session}/chats/{chatId}/messages/{messageId}` | `BuildRevoke(chat, sender, id)`; sender kosong = sendiri, JID pengirim = admin grup | Bubble dipertahankan sebagai "Pesan ini dihapus" (baris tidak dihapus). Hapus admin grup bergantung izin WhatsApp; penolakan tampil sebagai galat. Event `message.revoked`: `revokedMessageId`, `after.id` = id aksi. |
| Hapus untuk saya | Tidak ada endpoint resmi — klien menolak dengan galat jujur, tanpa request | App-state `regular_high` v3, index `[deleteMessageForMe, jid, keyId, fromMe?1:0, 0]`, `DeleteMessageForMeAction` | Sinkron ke perangkat lain tidak terjamin seketika (`syncGuaranteed:false`). UI membedakan: terhapus di sini + permintaan terkirim vs gagal vs "Sembunyikan di sini" (tombstone lokal saja, bukan fitur ini). Event masuk `events.DeleteForMe` → `message.delete_for_me`. |
| Teruskan asli | `POST /api/forwardMessage` `{session, chatId tujuan, messageId: "false_<chatId>_<id>"}` | `POST /api/{session}/forwardMessage` `{chatId, sourceChatId, messageId}`; rekonstruksi proto dari cache, `ContextInfo.IsForwarded=true` + `ForwardingScore` naik | Dukungan forward WAHA Remote tidak merata antar-engine; kegagalan tampil apa adanya. Media lama tanpa proto tersimpan di cache tidak bisa diteruskan (galat 409 jujur). Kiriman baru menyimpan proto sub-pesan agar bisa diteruskan. UI memakai pemilih chat tujuan, bukan salin teks. |
| Semat pesan | `POST .../messages/{id}/pin` / `unpin` `{duration}` (sebagian engine) | `PinInChatMessage{Key, Type: PIN_FOR_ALL/UNPIN_FOR_ALL, SenderTimestampMS}` + `MessageContextInfo.MessageAddOnDurationInSecs`; grup mengisi `Key.Participant` pengirim non-AD | Durasi hanya 24 jam / 7 hari / 30 hari (86400/604800/2592000). Maksimal 3 pesan tersemat aktif per chat. |
| Polling | `POST /api/sendPoll` `{session, chatId, poll:{name, options, multipleAnswers}}` | `POST /api/{session}/sendPoll`, `BuildPollCreation(name, options, selectable)` (1 = pilih satu, 0 = pilih beberapa) | 2–12 pilihan unik. Kirim + tampil polling masuk didukung; suara/vote polling belum ditangani. |
| Lokasi | `POST /api/sendLocation` `{session, chatId, latitude, longitude, title}` | `POST /api/{session}/sendLocation`, `LocationMessage` | Koordinat dimasukkan manual (lintang −90…90, bujur −180…180); tidak ada peta/pemilih lokasi dan tidak ada lokasi langsung (live location). Lokasi masuk menampilkan koordinat. |
| Kontak | `POST /api/sendContactVcard` `{session, chatId, contacts:[{fullName, phoneNumber}]}` | `POST /api/{session}/sendContactVcard`, `ContactMessage` dengan vCard | Satu kontak per kiriman; nomor 7–15 digit dengan kode negara. Kontak masuk menampilkan nama + nomor (blok vCard mentah disembunyikan dari bubble). |
| GIF | Kirim video MP4 dengan `GifPlayback` | Sama: kind `gif` hanya dari MP4 | Berkas `.gif` mentah ditolak dengan pesan "konversi belum tersedia" (tidak ada transcoding teruji). `.gif` tetap bisa dikirim sebagai dokumen. GIF masuk (`GifPlayback`) sudah diterima sebelumnya. |

## Ekstraksi pesan masuk

Engine mengekstrak polling (termasuk varian V2/V3/V5), lokasi beserta
koordinat, kontak beserta vCard, serta `isForwarded`/`forwardingScore`
dari `ContextInfo` semua tipe pesan. Protocol message masuk
(edit/revoke/pin) diterapkan ke cache dan disiarkan sebagai event
berbentuk WAHA, bukan bubble baru. Backfill tidak menghidupkan pesan
yang sudah di-revoke.

## Penyimpanan

Migrasi storage `0011_message_ops.sql` menambah `is_forwarded`,
`forwarding_score`, `pinned_until`. Nomor migrasi ini berpotensi
bertabrakan dengan pekerjaan paralel lain; koordinator integrasi yang
menyatukan penomoran akhir.

## Kemampuan (capabilities)

Engine embedded mengiklankan `message_edit`, `message_revoke`,
`message_delete_for_me`, `message_forward`, `message_pin`, `send_poll`,
`send_location`, `send_contact`, `send_gif_mp4: true`, dan
`send_gif_raw: false`. Untuk WAHA Remote, `message_delete_for_me` dan
`send_gif_raw` bernilai `false`.
