# Backend Grup/Komunitas/Saluran/Admin/Blokir

Wilayah: engine Go (`engine/wahadesk-engine/groups_admin.go`) +
`wahadesk-core` + `waha-client` + storage + UI drawer/dialog.
Tidak ada aksi live yang dijalankan saat pengembangan: semua verifikasi
unit/mock/fixture.

## API nyata (sumber)

Module cache `go.mau.fi/whatsmeow@v0.0.0-20261130232652-189ca997a8a8`
(`group.go`, `newsletter.go`, `user.go`, `types/group.go`,
`types/newsletter.go`, `types/user.go`), dikonfirmasi riset Exa
(OmniGate tier 0 `web_search_exa`) ke github.com/tulir/whatsmeow dan
WAHA resmi https://waha.devlike.pro/swagger/ :

| Fitur | whatsmeow | WAHA resmi |
|---|---|---|
| Buat grup | `CreateGroup(ReqCreateGroup{Name, Participants, GroupLinkedParent})` | `POST /api/{session}/groups` (belum terverifikasi payload di Remote) |
| Buat komunitas | `CreateGroup` dengan `GroupParent{IsParent:true}`; grup pengumuman dibuat server | — |
| Buat saluran | `CreateNewsletter(CreateNewsletterParams{Name, Description, Picture})` | `POST /api/{session}/channels` |
| Gabung via tautan | `JoinGroupWithLink(code)`, pratinjau `GetGroupInfoFromLink(code)` | — |
| Tambah/hapus/promote/demote | `UpdateGroupParticipants(jid, []JID, ParticipantChangeAdd/Remove/Promote/Demote)` | — |
| Nama/deskripsi/foto | `SetGroupName`, `SetGroupDescription` (=`SetGroupTopic`), `SetGroupPhoto` (nil = hapus) | — |
| Pengaturan | `SetGroupAnnounce` (hanya admin kirim), `SetGroupLocked` (hanya admin ubah info), `SetGroupJoinApprovalMode`, `SetGroupMemberAddMode` | — |
| Tautan undangan | `GetGroupInviteLink(jid, reset)` | — |
| Blokir/buka/daftar | `UpdateBlocklist(jid, BlocklistChangeActionBlock/Unblock, dhash)`, `GetBlocklist(dhash)` | `POST /api/{session}/contacts/{id}/block\|unblock` |
| Laporkan | **tidak ada API publik** (hanya reporting token internal `reportingtoken.go`) | tidak ada endpoint report |

Report karena itu jujur nonaktif: endpoint engine menjawab 501 dan UI
menampilkan tombol nonaktif beralasan. Report tidak dipalsukan sebagai
blokir.

## Endpoint engine

Pola path existing `/api/{session}/...` (chatId tidak di-encode di sini;
itu wilayah pekerja encoding):

- `POST groups` buat grup `{name, participants, description?, community_jid?}`
- `POST communities` buat komunitas `{name, description?}`
- `POST channels` buat saluran `{name, description?}`
- `POST groups/invite-info` pratinjau `{code}` (kode tidak di URL/log)
- `POST groups/join` gabung `{code}`
- `POST groups/{jid}/participants` `{action, participants}`
- `POST groups/{jid}/settings` `{name?, description?, announce_only?, locked?, join_approval?, member_add_admin_only?, photo_base64?, remove_photo?}`
- `GET groups/{jid}/invite-link?reset=1`
- `GET contacts/blocked`, `POST contacts/{jid}/block|unblock|report`

Gerbang izin: endpoint admin memeriksa peran sendiri dari `GroupInfo`
live (admin/superadmin) sebelum memanggil whatsmeow; anggota biasa
mendapat 403 beralasan. UI memakai `my_role` dari info grup untuk
mengaktifkan/menonaktifkan kontrol dengan alasan yang sama.

Hasil buat/gabung disimpan sebagai baris chat di cache engine dan
daftar terblokir di-cache di storage aplikasi (migration
`0009_blocked_contacts`) agar tampil seketika; sumber kebenaran tetap
WhatsApp.

## Capability

Embedded: `block_contact`, `blocked_list`, `create_group`,
`create_community`, `create_channel`, `join_group_link`, `group_admin`
= true; `report_contact` = false.
WAHA Remote: hanya `block_contact` + `create_channel` yang
terverifikasi endpoint-nya di swagger resmi; sisanya false sampai
payload Remote terverifikasi (UI nonaktif beralasan).

## Batas jujur

- Belum ada smoke test live (dilarang aksi nyata ke akun asli di tugas
  ini); terverifikasi mock HTTP + fake whatsmeow.
- Foto grup: path berkas JPEG lokal (maks 5 MB), belum ada pemilih
  berkas grafis khusus.
- Saluran: buat saja; follow/unfollow/hapus saluran di luar wilayah.
- Komunitas: buat parent + grup di dalam komunitas via
  `community_jid`; link/unlink grup existing belum diekspos UI.
