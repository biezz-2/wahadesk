package main

// Grup/komunitas/saluran/admin/blokir (wilayah BE groups-admin).
//
// API whatsmeow nyata yang dipakai (module cache
// go.mau.fi/whatsmeow@v0.0.0-20261130232652-189ca997a8a8, group.go /
// newsletter.go / user.go; dikonfirmasi juga via riset Exa ke
// github.com/tulir/whatsmeow dan WAHA https://waha.devlike.pro/swagger/):
//   - CreateGroup(ReqCreateGroup{Name, Participants, GroupParent{IsParent},
//     GroupLinkedParent{LinkedParentJID}}) — IsParent=true membuat
//     komunitas; grup pengumuman dibuat server otomatis.
//   - UpdateGroupParticipants(jid, []JID, ParticipantChangeAdd/Remove/
//     Promote/Demote)
//   - SetGroupName, SetGroupDescription (=SetGroupTopic), SetGroupPhoto
//     (avatar nil = hapus foto), SetGroupAnnounce (hanya admin kirim),
//     SetGroupLocked (hanya admin ubah info), SetGroupJoinApprovalMode,
//     SetGroupMemberAddMode (admin_add/all_member_add)
//   - GetGroupInviteLink, GetGroupInfoFromLink (pratinjau undangan),
//     JoinGroupWithLink
//   - CreateNewsletter(CreateNewsletterParams{Name, Description, Picture})
//   - GetBlocklist(dhash), UpdateBlocklist(jid, BlocklistChangeActionBlock/
//     Unblock, dhash)
// Report/laporkan: TIDAK ada API publik whatsmeow (hanya reporting token
// internal di reportingtoken.go) dan tidak ada endpoint WAHA resmi untuk
// report, jadi endpoint report menjawab 501 jujur dan UI menonaktifkannya
// dengan alasan. Jangan memalsukan report sebagai blokir.
//
// Endpoint HTTP (pola path existing /api/{session}/groups/{jid}/info;
// chatId tidak di-encode di sini — itu wilayah pekerja lain):
//   POST /api/{s}/groups                      buat grup {name,participants,description?,community_jid?}
//   POST /api/{s}/communities                 buat komunitas {name,description?}
//   POST /api/{s}/channels                    buat saluran {name,description?}
//   POST /api/{s}/groups/invite-info          pratinjau {code} (kode tidak di URL/log)
//   POST /api/{s}/groups/join                 gabung via tautan {code}
//   POST /api/{s}/groups/{jid}/participants   {action,participants}
//   POST /api/{s}/groups/{jid}/settings       {name?,description?,announce_only?,locked?,join_approval?,member_add_admin_only?,photo_base64?,remove_photo?}
//   GET  /api/{s}/groups/{jid}/invite-link    tautan undangan (?reset=1)
//   GET  /api/{s}/contacts/blocked            daftar terblokir
//   POST /api/{s}/contacts/{jid}/block|unblock|report
// Setara WAHA resmi: POST /api/{s}/contacts/{id}/block|unblock dan
// POST /api/{s}/channels (waha.devlike.pro/swagger).

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"net/http"
	"strings"
	"time"
	"unicode/utf8"

	"go.mau.fi/whatsmeow"
	"go.mau.fi/whatsmeow/types"
	"go.mau.fi/whatsmeow/types/events"
)

// groupAdminClient adalah permukaan whatsmeow yang dipakai wilayah ini;
// *whatsmeow.Client memenuhinya, test menyuntik fake (tanpa aksi live).
type groupAdminClient interface {
	CreateGroup(ctx context.Context, req whatsmeow.ReqCreateGroup) (*types.GroupInfo, error)
	UpdateGroupParticipants(ctx context.Context, jid types.JID, participantChanges []types.JID, action whatsmeow.ParticipantChange) ([]types.GroupParticipant, error)
	SetGroupName(ctx context.Context, jid types.JID, name string) error
	SetGroupDescription(ctx context.Context, jid types.JID, description string) error
	SetGroupPhoto(ctx context.Context, jid types.JID, avatar []byte) (string, error)
	SetGroupAnnounce(ctx context.Context, jid types.JID, announce bool) error
	SetGroupLocked(ctx context.Context, jid types.JID, locked bool) error
	SetGroupJoinApprovalMode(ctx context.Context, jid types.JID, mode bool) error
	SetGroupMemberAddMode(ctx context.Context, jid types.JID, mode types.GroupMemberAddMode) error
	GetGroupInfo(ctx context.Context, jid types.JID) (*types.GroupInfo, error)
	GetGroupInviteLink(ctx context.Context, jid types.JID, reset bool) (string, error)
	GetGroupInfoFromLink(ctx context.Context, code string) (*types.GroupInfo, error)
	JoinGroupWithLink(ctx context.Context, code string) (types.JID, error)
	CreateNewsletter(ctx context.Context, params whatsmeow.CreateNewsletterParams) (*types.NewsletterMetadata, error)
	GetBlocklist(ctx context.Context, dhash string) (*types.Blocklist, error)
	UpdateBlocklist(ctx context.Context, jid types.JID, action events.BlocklistChangeAction, dhash string) (*types.Blocklist, error)
}

func (e *Engine) groupAdmin(sr *SessionRunner) groupAdminClient {
	if e.groupAdminOverride != nil {
		return e.groupAdminOverride(sr)
	}
	if sr == nil || sr.client == nil {
		return nil
	}
	return sr.client
}

// ownJIDStrings: identitas sendiri (PN + LID) untuk gerbang admin.
func (e *Engine) ownJIDStrings(sr *SessionRunner) []string {
	if e.ownJIDsOverride != nil {
		return e.ownJIDsOverride(sr)
	}
	out := []string{}
	if sr == nil || sr.client == nil || sr.client.Store == nil {
		return out
	}
	if sr.client.Store.ID != nil {
		out = append(out, sr.client.Store.ID.ToNonAD().String())
	}
	if !sr.client.Store.LID.IsEmpty() {
		out = append(out, sr.client.Store.LID.ToNonAD().String())
	}
	return out
}

// myGroupRole menentukan peran sendiri dari peserta GroupInfo.
// Mengembalikan ("superadmin"|"admin"|"member"|"", ditemukan).
func myGroupRole(info *types.GroupInfo, own []string) (string, bool) {
	if info == nil {
		return "", false
	}
	ownSet := map[string]bool{}
	for _, o := range own {
		if o != "" {
			ownSet[o] = true
		}
	}
	for _, p := range info.Participants {
		cands := []string{p.JID.ToNonAD().String()}
		if !p.PhoneNumber.IsEmpty() {
			cands = append(cands, p.PhoneNumber.ToNonAD().String())
		}
		if !p.LID.IsEmpty() {
			cands = append(cands, p.LID.ToNonAD().String())
		}
		for _, c := range cands {
			if ownSet[c] {
				switch {
				case p.IsSuperAdmin:
					return "superadmin", true
				case p.IsAdmin:
					return "admin", true
				default:
					return "member", true
				}
			}
		}
	}
	return "", false
}

func isAdminRole(role string) bool { return role == "admin" || role == "superadmin" }

// groupInfoPayload: bentuk JSON bersama info grup/pratinjau/hasil buat.
// Field lama (chat_id/name/description/members/...) dipertahankan agar
// klien lama tetap jalan; field admin/settings adalah tambahan.
func (e *Engine) groupInfoPayload(sr *SessionRunner, info *types.GroupInfo) map[string]any {
	members := make([]map[string]any, 0, len(info.Participants))
	for _, p := range info.Participants {
		if sr != nil && !p.PhoneNumber.IsEmpty() && !p.LID.IsEmpty() {
			e.recordLIDMapping(sr, p.LID.ToNonAD().String(), p.PhoneNumber.ToNonAD().String())
		}
		rawJID := p.JID.ToNonAD().String()
		if !p.PhoneNumber.IsEmpty() {
			rawJID = p.PhoneNumber.ToNonAD().String()
		}
		canonJID, name, phone := rawJID, p.DisplayName, ""
		if sr != nil && e.cacheDB != nil {
			canonJID, name, phone = e.resolveSenderDisplay(sr, rawJID, p.DisplayName)
		}
		members = append(members, map[string]any{
			"jid":            canonJID,
			"name":           name,
			"phone":          phone,
			"is_admin":       p.IsAdmin || p.IsSuperAdmin,
			"is_super_admin": p.IsSuperAdmin,
			"error":          p.Error,
		})
	}
	role, _ := myGroupRole(info, e.ownJIDStrings(sr))
	var communityJID any
	if !info.LinkedParentJID.IsEmpty() {
		communityJID = info.LinkedParentJID.ToNonAD().String()
	}
	pcount := info.ParticipantCount
	if pcount == 0 {
		pcount = len(members)
	}
	return map[string]any{
		"chat_id":               info.JID.ToNonAD().String(),
		"name":                  info.Name,
		"description":           info.Topic,
		"community_jid":         communityJID,
		"community_name":        nil,
		"participant_count":     pcount,
		"members":               members,
		"is_announcement":       info.IsDefaultSubGroup,
		"is_community":          info.IsParent,
		"can_add_group":         isAdminRole(role),
		"my_role":               role,
		"announce_only":         info.IsAnnounce,
		"locked":                info.IsLocked,
		"join_approval":         info.IsJoinApprovalRequired,
		"member_add_admin_only": info.MemberAddMode == types.GroupMemberAddModeAdmin,
	}
}

// persistCreatedChat menyimpan baris chat hasil buat/gabung agar daftar
// chat langsung mengenalnya (tanpa menunggu pesan pertama).
func (e *Engine) persistCreatedChat(session, chatID, name string, isChannel, isCommunityParent bool) {
	if e.cacheDB == nil || chatID == "" {
		return
	}
	_, _ = e.cacheDB.Exec(`
		INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body, is_channel, is_community_parent)
		VALUES (?, ?, ?, 0, ?, '', ?, ?)
		ON CONFLICT(session_name, chat_id) DO UPDATE SET
			name = CASE WHEN excluded.name != '' THEN excluded.name ELSE chats.name END,
			is_channel = MAX(chats.is_channel, excluded.is_channel),
			is_community_parent = MAX(COALESCE(chats.is_community_parent,0), excluded.is_community_parent)
	`, session, chatID, name, time.Now().Unix(), boolToInt64(isChannel), boolToInt64(isCommunityParent))
}

func decodeJSONBody(w http.ResponseWriter, r *http.Request, max int64, v any) bool {
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, max)).Decode(v); err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid json"})
		return false
	}
	return true
}

func requireMethod(w http.ResponseWriter, r *http.Request, method string) bool {
	if r.Method != method {
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return false
	}
	return true
}

// parseParticipantJIDs memvalidasi daftar anggota: hanya JID pengguna
// (@s.whatsapp.net/@lid/@c.us), tanpa duplikat, batas wajar.
func parseParticipantJIDs(raw []string) ([]types.JID, error) {
	if len(raw) > 1024 {
		return nil, fmt.Errorf("terlalu banyak peserta (maks 1024)")
	}
	seen := map[string]bool{}
	out := make([]types.JID, 0, len(raw))
	for _, s := range raw {
		jid, err := parseTargetJID(strings.TrimSpace(s))
		if err != nil || jid.User == "" {
			return nil, fmt.Errorf("JID peserta tidak valid: %q", s)
		}
		if !isUserServer(jid.Server) {
			return nil, fmt.Errorf("peserta harus kontak pengguna, bukan %s", jid.Server)
		}
		key := jid.ToNonAD().String()
		if seen[key] {
			continue
		}
		seen[key] = true
		out = append(out, jid.ToNonAD())
	}
	return out, nil
}

// extractInviteCode menerima tautan penuh chat.whatsapp.com/<kode> atau
// kode mentah; menolak URL lain agar tidak mengirim kode ke tempat salah.
func extractInviteCode(raw string) (string, error) {
	s := strings.TrimSpace(raw)
	if s == "" {
		return "", fmt.Errorf("tautan undangan kosong")
	}
	for _, prefix := range []string{"https://chat.whatsapp.com/", "http://chat.whatsapp.com/", "chat.whatsapp.com/"} {
		if strings.HasPrefix(s, prefix) {
			s = strings.TrimPrefix(s, prefix)
			break
		}
	}
	if strings.Contains(s, "://") || strings.Contains(s, "/") || strings.Contains(s, "?") {
		return "", fmt.Errorf("tautan undangan tidak dikenal; gunakan tautan chat.whatsapp.com")
	}
	if len(s) < 10 || len(s) > 64 {
		return "", fmt.Errorf("kode undangan tidak valid")
	}
	for _, c := range s {
		if !(c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= '0' && c <= '9' || c == '-' || c == '_') {
			return "", fmt.Errorf("kode undangan tidak valid")
		}
	}
	return s, nil
}

type createGroupRequest struct {
	Name         string   `json:"name"`
	Participants []string `json:"participants"`
	Description  string   `json:"description"`
	CommunityJID string   `json:"community_jid"`
}

// handleCreateGroup membuat grup biasa, grup di dalam komunitas
// (community_jid), atau komunitas (isCommunity=true via handleCreateCommunity).
func (e *Engine) handleCreateGroup(w http.ResponseWriter, r *http.Request, sr *SessionRunner, isCommunity bool) {
	if !requireMethod(w, r, http.MethodPost) {
		return
	}
	var req createGroupRequest
	if !decodeJSONBody(w, r, 256<<10, &req) {
		return
	}
	name := strings.TrimSpace(req.Name)
	kind := "grup"
	if isCommunity {
		kind = "komunitas"
	}
	if name == "" {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "nama " + kind + " wajib diisi"})
		return
	}
	if utf8.RuneCountInString(name) > 100 {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "nama " + kind + " terlalu panjang (maks 100 karakter)"})
		return
	}
	participants, err := parseParticipantJIDs(req.Participants)
	if err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": err.Error()})
		return
	}
	if !isCommunity && len(participants) == 0 {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "pilih minimal satu anggota grup"})
		return
	}
	cli := e.groupAdmin(sr)
	if cli == nil {
		writeJSON(w, http.StatusServiceUnavailable, map[string]string{"error": "engine WhatsApp belum terhubung"})
		return
	}
	createReq := whatsmeow.ReqCreateGroup{Name: name, Participants: participants}
	createReq.IsParent = isCommunity
	if !isCommunity && strings.TrimSpace(req.CommunityJID) != "" {
		parent, perr := parseTargetJID(req.CommunityJID)
		if perr != nil || parent.Server != types.GroupServer {
			writeJSON(w, http.StatusBadRequest, map[string]string{"error": "community_jid tidak valid"})
			return
		}
		createReq.LinkedParentJID = parent.ToNonAD()
	}
	ctx, cancel := context.WithTimeout(r.Context(), 20*time.Second)
	defer cancel()
	info, err := cli.CreateGroup(ctx, createReq)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": "gagal membuat " + kind + ": " + err.Error()})
		return
	}
	// Deskripsi awal: kegagalan tidak membatalkan grup yang sudah jadi,
	// tapi dilaporkan jujur di field warning (bukan senyap).
	warning := ""
	if desc := strings.TrimSpace(req.Description); desc != "" {
		if derr := cli.SetGroupDescription(ctx, info.JID, desc); derr != nil {
			warning = kind + " dibuat, tetapi deskripsi gagal diatur: " + derr.Error()
		} else {
			info.Topic = desc
		}
	}
	e.persistCreatedChat(sr.name, info.JID.ToNonAD().String(), info.Name, false, isCommunity)
	payload := e.groupInfoPayload(sr, info)
	if warning != "" {
		payload["warning"] = warning
	}
	// Peserta yang gagal ditambah server (error code per peserta).
	failed := []string{}
	for _, p := range info.Participants {
		if p.Error != 0 {
			failed = append(failed, fmt.Sprintf("%s (kode %d)", p.JID.ToNonAD().String(), p.Error))
		}
	}
	if len(failed) > 0 {
		payload["failed_participants"] = failed
	}
	writeJSON(w, http.StatusCreated, payload)
}

func (e *Engine) handleCreateChannel(w http.ResponseWriter, r *http.Request, sr *SessionRunner) {
	if !requireMethod(w, r, http.MethodPost) {
		return
	}
	var req struct {
		Name        string `json:"name"`
		Description string `json:"description"`
	}
	if !decodeJSONBody(w, r, 64<<10, &req) {
		return
	}
	name := strings.TrimSpace(req.Name)
	if name == "" {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "nama saluran wajib diisi"})
		return
	}
	cli := e.groupAdmin(sr)
	if cli == nil {
		writeJSON(w, http.StatusServiceUnavailable, map[string]string{"error": "engine WhatsApp belum terhubung"})
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 20*time.Second)
	defer cancel()
	meta, err := cli.CreateNewsletter(ctx, whatsmeow.CreateNewsletterParams{
		Name:        name,
		Description: strings.TrimSpace(req.Description),
	})
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": "gagal membuat saluran: " + err.Error()})
		return
	}
	chatID := meta.ID.ToNonAD().String()
	chanName := meta.ThreadMeta.Name.Text
	if chanName == "" {
		chanName = name
	}
	e.persistCreatedChat(sr.name, chatID, chanName, true, false)
	writeJSON(w, http.StatusCreated, map[string]any{
		"chat_id":          chatID,
		"name":             chanName,
		"description":      meta.ThreadMeta.Description.Text,
		"subscriber_count": meta.ThreadMeta.SubscriberCount,
		"invite_code":      meta.ThreadMeta.InviteCode,
	})
}

func (e *Engine) handleGroupInviteInfo(w http.ResponseWriter, r *http.Request, sr *SessionRunner) {
	if !requireMethod(w, r, http.MethodPost) {
		return
	}
	var req struct {
		Code string `json:"code"`
	}
	if !decodeJSONBody(w, r, 16<<10, &req) {
		return
	}
	code, err := extractInviteCode(req.Code)
	if err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": err.Error()})
		return
	}
	cli := e.groupAdmin(sr)
	if cli == nil {
		writeJSON(w, http.StatusServiceUnavailable, map[string]string{"error": "engine WhatsApp belum terhubung"})
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 15*time.Second)
	defer cancel()
	info, err := cli.GetGroupInfoFromLink(ctx, code)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": "tautan undangan tidak dapat dibaca: " + err.Error()})
		return
	}
	writeJSON(w, http.StatusOK, e.groupInfoPayload(sr, info))
}

func (e *Engine) handleJoinGroup(w http.ResponseWriter, r *http.Request, sr *SessionRunner) {
	if !requireMethod(w, r, http.MethodPost) {
		return
	}
	var req struct {
		Code string `json:"code"`
	}
	if !decodeJSONBody(w, r, 16<<10, &req) {
		return
	}
	code, err := extractInviteCode(req.Code)
	if err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": err.Error()})
		return
	}
	cli := e.groupAdmin(sr)
	if cli == nil {
		writeJSON(w, http.StatusServiceUnavailable, map[string]string{"error": "engine WhatsApp belum terhubung"})
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 20*time.Second)
	defer cancel()
	jid, err := cli.JoinGroupWithLink(ctx, code)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": "gagal bergabung ke grup: " + err.Error()})
		return
	}
	chatID := jid.ToNonAD().String()
	// Nama grup untuk baris chat; kegagalan ambil info tidak membatalkan
	// gabung yang sudah berhasil, tapi nama kosong dilaporkan apa adanya.
	name := ""
	if info, ierr := cli.GetGroupInfo(ctx, jid); ierr == nil && info != nil {
		name = info.Name
		e.persistCreatedChat(sr.name, chatID, name, false, info.IsParent)
		writeJSON(w, http.StatusOK, e.groupInfoPayload(sr, info))
		return
	}
	e.persistCreatedChat(sr.name, chatID, name, false, false)
	writeJSON(w, http.StatusOK, map[string]any{"chat_id": chatID, "name": name, "warning": "berhasil bergabung, tetapi info grup belum dapat dimuat"})
}

// requireGroupAdmin: gerbang izin server-side. Kontrol admin hanya jalan
// bila peran sendiri admin/superadmin menurut GroupInfo live.
func (e *Engine) requireGroupAdmin(ctx context.Context, cli groupAdminClient, sr *SessionRunner, jid types.JID) (*types.GroupInfo, string, error) {
	info, err := cli.GetGroupInfo(ctx, jid)
	if err != nil {
		return nil, "", fmt.Errorf("info grup tidak dapat dimuat: %w", err)
	}
	role, found := myGroupRole(info, e.ownJIDStrings(sr))
	if !found {
		return info, role, fmt.Errorf("Anda bukan anggota grup ini")
	}
	if !isAdminRole(role) {
		return info, role, fmt.Errorf("hanya admin grup yang dapat melakukan ini")
	}
	return info, role, nil
}

func (e *Engine) handleGroupParticipants(w http.ResponseWriter, r *http.Request, sr *SessionRunner, rawGroupJID string) {
	if !requireMethod(w, r, http.MethodPost) {
		return
	}
	var req struct {
		Action       string   `json:"action"`
		Participants []string `json:"participants"`
	}
	if !decodeJSONBody(w, r, 256<<10, &req) {
		return
	}
	var change whatsmeow.ParticipantChange
	switch req.Action {
	case "add":
		change = whatsmeow.ParticipantChangeAdd
	case "remove":
		change = whatsmeow.ParticipantChangeRemove
	case "promote":
		change = whatsmeow.ParticipantChangePromote
	case "demote":
		change = whatsmeow.ParticipantChangeDemote
	default:
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "action harus add/remove/promote/demote"})
		return
	}
	participants, err := parseParticipantJIDs(req.Participants)
	if err != nil || len(participants) == 0 {
		msg := "pilih minimal satu anggota"
		if err != nil {
			msg = err.Error()
		}
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": msg})
		return
	}
	jid, err := parseTargetJID(rawGroupJID)
	if err != nil || jid.Server != types.GroupServer {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "JID grup tidak valid"})
		return
	}
	cli := e.groupAdmin(sr)
	if cli == nil {
		writeJSON(w, http.StatusServiceUnavailable, map[string]string{"error": "engine WhatsApp belum terhubung"})
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 20*time.Second)
	defer cancel()
	if _, _, err := e.requireGroupAdmin(ctx, cli, sr, jid); err != nil {
		writeJSON(w, http.StatusForbidden, map[string]string{"error": err.Error()})
		return
	}
	updated, err := cli.UpdateGroupParticipants(ctx, jid, participants, change)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": "gagal mengubah anggota: " + err.Error()})
		return
	}
	results := make([]map[string]any, 0, len(updated))
	for _, p := range updated {
		results = append(results, map[string]any{
			"jid": p.JID.ToNonAD().String(), "is_admin": p.IsAdmin || p.IsSuperAdmin,
			"is_super_admin": p.IsSuperAdmin, "error": p.Error,
		})
	}
	writeJSON(w, http.StatusOK, map[string]any{"action": req.Action, "participants": results})
}

type groupSettingsRequest struct {
	Name               *string `json:"name"`
	Description        *string `json:"description"`
	AnnounceOnly       *bool   `json:"announce_only"`
	Locked             *bool   `json:"locked"`
	JoinApproval       *bool   `json:"join_approval"`
	MemberAddAdminOnly *bool   `json:"member_add_admin_only"`
	PhotoBase64        *string `json:"photo_base64"`
	RemovePhoto        bool    `json:"remove_photo"`
}

func (e *Engine) handleGroupSettings(w http.ResponseWriter, r *http.Request, sr *SessionRunner, rawGroupJID string) {
	if !requireMethod(w, r, http.MethodPost) {
		return
	}
	var req groupSettingsRequest
	if !decodeJSONBody(w, r, 8<<20, &req) {
		return
	}
	jid, err := parseTargetJID(rawGroupJID)
	if err != nil || jid.Server != types.GroupServer {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "JID grup tidak valid"})
		return
	}
	cli := e.groupAdmin(sr)
	if cli == nil {
		writeJSON(w, http.StatusServiceUnavailable, map[string]string{"error": "engine WhatsApp belum terhubung"})
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 25*time.Second)
	defer cancel()
	info, _, err := e.requireGroupAdmin(ctx, cli, sr, jid)
	if err != nil {
		writeJSON(w, http.StatusForbidden, map[string]string{"error": err.Error()})
		return
	}
	// Terapkan berurutan; kegagalan di tengah dilaporkan dengan daftar
	// yang sudah berhasil agar UI tidak mengklaim semua tersimpan.
	applied := []string{}
	fail := func(step string, err error) {
		writeJSON(w, http.StatusBadGateway, map[string]any{
			"error":   "gagal mengatur " + step + ": " + err.Error(),
			"applied": applied,
		})
	}
	if req.Name != nil {
		name := strings.TrimSpace(*req.Name)
		if name == "" {
			writeJSON(w, http.StatusBadRequest, map[string]string{"error": "nama grup tidak boleh kosong"})
			return
		}
		if err := cli.SetGroupName(ctx, jid, name); err != nil {
			fail("nama grup", err)
			return
		}
		info.Name = name
		applied = append(applied, "name")
	}
	if req.Description != nil {
		if err := cli.SetGroupDescription(ctx, jid, strings.TrimSpace(*req.Description)); err != nil {
			fail("deskripsi grup", err)
			return
		}
		info.Topic = strings.TrimSpace(*req.Description)
		applied = append(applied, "description")
	}
	if req.PhotoBase64 != nil || req.RemovePhoto {
		var avatar []byte
		if !req.RemovePhoto {
			avatar, err = base64.StdEncoding.DecodeString(strings.TrimSpace(*req.PhotoBase64))
			if err != nil || len(avatar) == 0 || len(avatar) > 5<<20 {
				writeJSON(w, http.StatusBadRequest, map[string]string{"error": "foto grup tidak valid (JPEG, maks 5 MB)"})
				return
			}
		}
		if _, err := cli.SetGroupPhoto(ctx, jid, avatar); err != nil {
			fail("foto grup", err)
			return
		}
		applied = append(applied, "photo")
	}
	if req.AnnounceOnly != nil {
		if err := cli.SetGroupAnnounce(ctx, jid, *req.AnnounceOnly); err != nil {
			fail("pengaturan kirim pesan", err)
			return
		}
		info.IsAnnounce = *req.AnnounceOnly
		applied = append(applied, "announce_only")
	}
	if req.Locked != nil {
		if err := cli.SetGroupLocked(ctx, jid, *req.Locked); err != nil {
			fail("pengaturan ubah info grup", err)
			return
		}
		info.IsLocked = *req.Locked
		applied = append(applied, "locked")
	}
	if req.JoinApproval != nil {
		if err := cli.SetGroupJoinApprovalMode(ctx, jid, *req.JoinApproval); err != nil {
			fail("persetujuan anggota baru", err)
			return
		}
		info.IsJoinApprovalRequired = *req.JoinApproval
		applied = append(applied, "join_approval")
	}
	if req.MemberAddAdminOnly != nil {
		mode := types.GroupMemberAddModeAllMember
		if *req.MemberAddAdminOnly {
			mode = types.GroupMemberAddModeAdmin
		}
		if err := cli.SetGroupMemberAddMode(ctx, jid, mode); err != nil {
			fail("pengaturan tambah anggota", err)
			return
		}
		info.MemberAddMode = mode
		applied = append(applied, "member_add_admin_only")
	}
	if len(applied) == 0 {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "tidak ada pengaturan yang diubah"})
		return
	}
	if req.Name != nil {
		e.persistCreatedChat(sr.name, jid.ToNonAD().String(), info.Name, false, info.IsParent)
	}
	payload := e.groupInfoPayload(sr, info)
	payload["applied"] = applied
	writeJSON(w, http.StatusOK, payload)
}

func (e *Engine) handleGroupInviteLink(w http.ResponseWriter, r *http.Request, sr *SessionRunner, rawGroupJID string) {
	if !requireMethod(w, r, http.MethodGet) {
		return
	}
	jid, err := parseTargetJID(rawGroupJID)
	if err != nil || jid.Server != types.GroupServer {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "JID grup tidak valid"})
		return
	}
	cli := e.groupAdmin(sr)
	if cli == nil {
		writeJSON(w, http.StatusServiceUnavailable, map[string]string{"error": "engine WhatsApp belum terhubung"})
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 15*time.Second)
	defer cancel()
	if _, _, err := e.requireGroupAdmin(ctx, cli, sr, jid); err != nil {
		writeJSON(w, http.StatusForbidden, map[string]string{"error": err.Error()})
		return
	}
	link, err := cli.GetGroupInviteLink(ctx, jid, r.URL.Query().Get("reset") == "1")
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": "gagal mengambil tautan undangan: " + err.Error()})
		return
	}
	writeJSON(w, http.StatusOK, map[string]string{"invite_link": link})
}

// blocklistPayload mengubah types.Blocklist jadi daftar kontak terblokir
// aktif dengan nama/nomor ter-resolve (LID tidak ditampilkan sebagai nomor).
func (e *Engine) blocklistPayload(sr *SessionRunner, bl *types.Blocklist) []map[string]any {
	out := []map[string]any{}
	if bl == nil {
		return out
	}
	for _, item := range bl.Items {
		if !item.Active {
			continue
		}
		raw := ""
		if !item.PN.IsEmpty() {
			raw = item.PN.ToNonAD().String()
		} else if !item.LID.IsEmpty() {
			raw = item.LID.ToNonAD().String()
		}
		if raw == "" {
			continue
		}
		if sr != nil && !item.PN.IsEmpty() && !item.LID.IsEmpty() {
			e.recordLIDMapping(sr, item.LID.ToNonAD().String(), item.PN.ToNonAD().String())
		}
		canon, name, phone := raw, "", ""
		if sr != nil && e.cacheDB != nil {
			canon, name, phone = e.resolveSenderDisplay(sr, raw, "")
		}
		out = append(out, map[string]any{"jid": canon, "name": name, "phone": phone, "blocked": true})
	}
	return out
}

func (e *Engine) handleBlockedContacts(w http.ResponseWriter, r *http.Request, sr *SessionRunner) {
	if !requireMethod(w, r, http.MethodGet) {
		return
	}
	cli := e.groupAdmin(sr)
	if cli == nil {
		writeJSON(w, http.StatusServiceUnavailable, map[string]string{"error": "engine WhatsApp belum terhubung"})
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 15*time.Second)
	defer cancel()
	bl, err := cli.GetBlocklist(ctx, "")
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": "daftar terblokir tidak dapat dimuat: " + err.Error()})
		return
	}
	writeJSON(w, http.StatusOK, e.blocklistPayload(sr, bl))
}

func (e *Engine) handleBlockContact(w http.ResponseWriter, r *http.Request, sr *SessionRunner, rawJID string, block bool) {
	if !requireMethod(w, r, http.MethodPost) {
		return
	}
	jid, err := parseTargetJID(rawJID)
	if err != nil || !isUserServer(jid.Server) {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "hanya kontak pengguna yang dapat diblokir"})
		return
	}
	cli := e.groupAdmin(sr)
	if cli == nil {
		writeJSON(w, http.StatusServiceUnavailable, map[string]string{"error": "engine WhatsApp belum terhubung"})
		return
	}
	action := events.BlocklistChangeActionUnblock
	verb := "membuka blokir"
	if block {
		action = events.BlocklistChangeActionBlock
		verb = "memblokir"
	}
	ctx, cancel := context.WithTimeout(r.Context(), 15*time.Second)
	defer cancel()
	bl, err := cli.UpdateBlocklist(ctx, jid.ToNonAD(), action, "")
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": "gagal " + verb + " kontak: " + err.Error()})
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{
		"jid":              jid.ToNonAD().String(),
		"blocked":          block,
		"blocked_contacts": e.blocklistPayload(sr, bl),
	})
}

// handleReportContact: jujur tidak didukung (lihat kepala berkas).
func (e *Engine) handleReportContact(w http.ResponseWriter, r *http.Request, sr *SessionRunner, rawJID string) {
	writeJSON(w, http.StatusNotImplemented, map[string]string{
		"error": "Laporkan tidak tersedia: whatsmeow/WAHA tidak menyediakan API report; gunakan Blokir atau laporkan lewat aplikasi WhatsApp di ponsel.",
	})
}
