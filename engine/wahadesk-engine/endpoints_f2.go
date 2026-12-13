package main

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"net/http"
	"strconv"
	"strings"
	"time"

	"go.mau.fi/whatsmeow"
	"go.mau.fi/whatsmeow/appstate"
	waE2E "go.mau.fi/whatsmeow/proto/waE2E"
	"go.mau.fi/whatsmeow/types"
	"go.mau.fi/whatsmeow/types/events"
	"google.golang.org/protobuf/proto"
)

// isViewOnceMessage detects WhatsApp View-Once envelopes and media flags (F2-07).
func isViewOnceMessage(m *waE2E.Message) bool {
	if m == nil {
		return false
	}
	if m.GetViewOnceMessage() != nil ||
		m.GetViewOnceMessageV2() != nil ||
		m.GetViewOnceMessageV2Extension() != nil {
		return true
	}
	if ephem := m.GetEphemeralMessage(); ephem != nil && isViewOnceMessage(ephem.GetMessage()) {
		return true
	}
	if img := m.GetImageMessage(); img != nil && img.GetViewOnce() {
		return true
	}
	if vid := m.GetVideoMessage(); vid != nil && vid.GetViewOnce() {
		return true
	}
	if aud := m.GetAudioMessage(); aud != nil && aud.GetViewOnce() {
		return true
	}
	return false
}

// extractEphemeralSeconds returns the disappearing-message TTL in seconds, if set (F2-07).
func extractEphemeralSeconds(m *waE2E.Message) int64 {
	if m == nil {
		return 0
	}
	if ephem := m.GetEphemeralMessage(); ephem != nil {
		if sec := extractEphemeralSeconds(ephem.GetMessage()); sec > 0 {
			return sec
		}
	}
	var ci *waE2E.ContextInfo
	switch {
	case m.GetExtendedTextMessage() != nil:
		ci = m.GetExtendedTextMessage().GetContextInfo()
	case m.GetImageMessage() != nil:
		ci = m.GetImageMessage().GetContextInfo()
	case m.GetVideoMessage() != nil:
		ci = m.GetVideoMessage().GetContextInfo()
	case m.GetDocumentMessage() != nil:
		ci = m.GetDocumentMessage().GetContextInfo()
	case m.GetAudioMessage() != nil:
		ci = m.GetAudioMessage().GetContextInfo()
	case m.GetStickerMessage() != nil:
		ci = m.GetStickerMessage().GetContextInfo()
	}
	if ci != nil && ci.GetExpiration() > 0 {
		return int64(ci.GetExpiration())
	}
	return 0
}

func unwrapEphemeral(m *waE2E.Message) *waE2E.Message {
	if m == nil {
		return nil
	}
	if ephem := m.GetEphemeralMessage(); ephem != nil && ephem.GetMessage() != nil {
		return ephem.GetMessage()
	}
	return m
}

// handleCapabilities reports the embedded Go engine capability flags (F2-05).
func (e *Engine) handleCapabilities(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodGet {
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return
	}
	writeJSON(w, http.StatusOK, map[string]bool{
		"appstate_sync":           true,
		"labels_sync":             false,
		"group_info":              true,
		"communities":             true,
		"status_post":             true,
		"receipts_ack":            true,
		"calls_audio_1to1":        false,
		"calls_video_1to1":        false,
		"calls_group":             false,
		"remote_waha":             false,
		"presence":                false,
		"typing":                  false,
		"archive_remote":          false,
		"status_list":             true,
		"channels":                true,
		"contacts":                false,
		"star_sync":               true,
		"sticker_sync":            true,
		"sticker_installed_packs": false,
		"pairing_code":            true,
		// Grup/komunitas/saluran/admin/blokir via whatsmeow nyata
		// (groups_admin.go); report tidak ada API-nya.
		"block_contact":         true,
		"blocked_list":          true,
		"report_contact":        false,
		"create_group":          true,
		"create_community":      true,
		"create_channel":        true,
		"join_group_link":       true,
		"group_admin":           true,
		"message_edit":          true,
		"message_revoke":        true,
		"message_delete_for_me": true,
		"message_forward":       true,
		"message_pin":           true,
		"send_poll":             true,
		"send_location":         true,
		"send_contact":          true,
		"send_gif_mp4":          true,
		"send_gif_raw":          false,
	})
}

// handleReceiptEvent maps WhatsApp delivery/read receipts to message acks (F2-06).
func (e *Engine) handleReceiptEvent(r *SessionRunner, evt *events.Receipt) {
	if evt == nil || len(evt.MessageIDs) == 0 {
		return
	}
	var ack int64
	switch evt.Type {
	case types.ReceiptTypeDelivered:
		ack = 2
	case types.ReceiptTypeRead, types.ReceiptTypeReadSelf, types.ReceiptTypePlayed, types.ReceiptTypePlayedSelf:
		ack = 3
	default:
		return
	}
	chatID := evt.Chat.ToNonAD().String()
	for _, mid := range evt.MessageIDs {
		_, _ = e.cacheDB.Exec(
			`UPDATE messages SET ack = MAX(ack, ?) WHERE session_name = ? AND message_id = ?`,
			ack, r.name, mid,
		)
		e.broadcast(wsEnvelope{
			ID:      fmt.Sprintf("ack-%s-%s-%d", r.name, mid, ack),
			Event:   "message.ack",
			Session: r.name,
			Payload: map[string]any{
				"id":     mid,
				"chatId": chatID,
				"ack":    ack,
			},
		})
	}
}

// handleGroupInfo fetches live group metadata, description, parent community, and participants (F2-06).
func (e *Engine) handleGroupInfo(w http.ResponseWriter, r *http.Request, sr *SessionRunner, rawGroupJID string) {
	if r.Method != http.MethodGet {
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return
	}
	jid, err := parseTargetJID(rawGroupJID)
	if err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": err.Error()})
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 12*time.Second)
	defer cancel()
	info, err := sr.client.GetGroupInfo(ctx, jid)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": err.Error()})
		return
	}

	members := make([]map[string]any, 0, len(info.Participants))
	myJID := ""
	myLID := ""
	if sr.client.Store.ID != nil {
		myJID = sr.client.Store.ID.ToNonAD().String()
	}
	if !sr.client.Store.LID.IsEmpty() {
		myLID = sr.client.Store.LID.ToNonAD().String()
	}
	amAdmin := false
	for _, p := range info.Participants {
		// Participants carry both identities when revealed: record the
		// mapping and resolve name/phone through it (issue 1+2).
		if !p.PhoneNumber.IsEmpty() && !p.LID.IsEmpty() {
			e.recordLIDMapping(sr, p.LID.ToNonAD().String(), p.PhoneNumber.ToNonAD().String())
		}
		e.recordAltPair(sr, p.JID, p.PhoneNumber)
		e.recordAltPair(sr, p.JID, p.LID)
		rawJID := p.JID.ToNonAD().String()
		if !p.PhoneNumber.IsEmpty() {
			rawJID = p.PhoneNumber.ToNonAD().String()
		}
		canonJID, name, phone := e.resolveSenderDisplay(sr, rawJID, p.DisplayName)
		isAdmin := p.IsAdmin || p.IsSuperAdmin
		pjid := p.JID.ToNonAD().String()
		if isAdmin && ((myJID != "" && (pjid == myJID || canonJID == myJID)) || (myLID != "" && pjid == myLID)) {
			amAdmin = true
		}
		members = append(members, map[string]any{
			"jid":      canonJID,
			"name":     name,
			"phone":    phone,
			"is_admin": isAdmin,
		})
	}

	var communityJID any = nil
	var communityName any = nil
	if !info.LinkedParentJID.IsEmpty() {
		cj := info.LinkedParentJID.ToNonAD().String()
		communityJID = cj
		if pinfo, perr := sr.client.GetGroupInfo(ctx, info.LinkedParentJID); perr == nil && pinfo != nil {
			communityName = pinfo.Name
		}
	}

	// Persist relasi grup->komunitas agar daftar chat mengenalnya tanpa
	// harus membuka info grup lagi.
	{
		cj, cn := "", ""
		if communityJID != nil {
			cj, _ = communityJID.(string)
		}
		if communityName != nil {
			cn, _ = communityName.(string)
		}
		isAnn := 0
		if info.IsDefaultSubGroup {
			isAnn = 1
		}
		_, _ = e.cacheDB.Exec(`
			INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body, community_jid, community_name, is_announcement)
			VALUES (?, ?, ?, 0, 0, '', ?, ?, ?)
			ON CONFLICT(session_name, chat_id) DO UPDATE SET
				name = CASE WHEN excluded.name != '' THEN excluded.name ELSE chats.name END,
				community_jid = excluded.community_jid,
				community_name = CASE WHEN excluded.community_name != '' THEN excluded.community_name ELSE chats.community_name END,
				is_announcement = excluded.is_announcement
		`, sr.name, info.JID.ToNonAD().String(), info.Name, cj, cn, isAnn)
	}

	_ = amAdmin
	payload := e.groupInfoPayload(sr, info)
	payload["community_name"] = communityName
	writeJSON(w, http.StatusOK, payload)
}

// handleCommunities mengembalikan pohon komunitas persisten yang
// disegarkan live: parent, pengumuman, subgrup yang diikuti (dengan nama
// dari GroupInfo, termasuk yang belum punya percakapan / di luar jendela
// chat) dan subgrup yang bisa diikuti. Timeout per komunitas; kegagalan
// sebagian tercatat di field error node komunitas itu, bukan senyap.
// Channel (@newsletter) tidak punya relasi ke komunitas di protokol
// whatsmeow, jadi tidak dimodelkan di sini (lihat communities.go).
func (e *Engine) handleCommunities(w http.ResponseWriter, r *http.Request, sr *SessionRunner) {
	if r.Method != http.MethodGet {
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return
	}
	// Deadline keseluruhan di bawah timeout klien (15 dtk); di dalamnya
	// setiap komunitas punya timeout GetSubGroups sendiri (6 dtk, paralel).
	ctx, cancel := context.WithTimeout(r.Context(), 12*time.Second)
	defer cancel()
	nodes, err := e.communitiesForSession(ctx, sr)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": err.Error()})
		return
	}
	if nodes == nil {
		nodes = []communityNode{}
	}
	writeJSON(w, http.StatusOK, nodes)
}

// handleLeaveGroup exits a WhatsApp group (F2-06).
func (e *Engine) handleLeaveGroup(w http.ResponseWriter, r *http.Request, sr *SessionRunner, rawGroupJID string) {
	if r.Method != http.MethodPost {
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return
	}
	jid, err := parseTargetJID(rawGroupJID)
	if err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": err.Error()})
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 12*time.Second)
	defer cancel()
	if err := sr.client.LeaveGroup(ctx, jid); err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": err.Error()})
		return
	}
	writeJSON(w, http.StatusOK, map[string]string{"status": "left"})
}

func parseHexARGB(hexColor string) uint32 {
	clean := strings.TrimPrefix(strings.TrimSpace(hexColor), "#")
	if len(clean) == 6 {
		if v, err := strconv.ParseUint(clean, 16, 32); err == nil {
			return 0xFF000000 | uint32(v)
		}
	}
	return 0xFF103529
}

// handlePostStatus publishes a text or media status update to status@broadcast (F2-06).
func (e *Engine) handlePostStatus(w http.ResponseWriter, r *http.Request, sr *SessionRunner) {
	var req struct {
		Kind          string `json:"kind"`
		Text          string `json:"text"`
		BackgroundHex string `json:"background_hex"`
		MediaKind     string `json:"media_kind"`
		Filename      string `json:"filename"`
		Mimetype      string `json:"mimetype"`
		DataBase64    string `json:"data_base64"`
		Caption       string `json:"caption"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 36*1024*1024)).Decode(&req); err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid json"})
		return
	}
	var waMsg *waE2E.Message
	switch req.Kind {
	case "text":
		text := strings.TrimSpace(req.Text)
		if text == "" {
			writeJSON(w, http.StatusBadRequest, map[string]string{"error": "empty status text"})
			return
		}
		argb := parseHexARGB(req.BackgroundHex)
		waMsg = &waE2E.Message{
			ExtendedTextMessage: &waE2E.ExtendedTextMessage{
				Text:           proto.String(text),
				BackgroundArgb: proto.Uint32(argb),
				TextArgb:       proto.Uint32(0xFFFFFFFF),
			},
		}
	case "media":
		rawBytes, err := base64.StdEncoding.DecodeString(req.DataBase64)
		if err != nil || len(rawBytes) == 0 || len(rawBytes) > maxMediaBytes {
			writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid status media"})
			return
		}
		mime := req.Mimetype
		if mime == "" {
			mime = http.DetectContentType(rawBytes)
		}
		mediaType := whatsmeow.MediaImage
		if req.MediaKind == "video" {
			mediaType = whatsmeow.MediaVideo
		}
		uploaded, err := sr.client.Upload(r.Context(), rawBytes, mediaType)
		if err != nil {
			writeJSON(w, http.StatusBadGateway, map[string]string{"error": err.Error()})
			return
		}
		if req.MediaKind == "video" {
			waMsg = &waE2E.Message{
				VideoMessage: &waE2E.VideoMessage{
					URL:           proto.String(uploaded.URL),
					DirectPath:    proto.String(uploaded.DirectPath),
					MediaKey:      uploaded.MediaKey,
					Mimetype:      proto.String(mime),
					Caption:       proto.String(req.Caption),
					FileEncSHA256: uploaded.FileEncSHA256,
					FileSHA256:    uploaded.FileSHA256,
					FileLength:    proto.Uint64(uint64(len(rawBytes))),
				},
			}
		} else {
			waMsg = &waE2E.Message{
				ImageMessage: &waE2E.ImageMessage{
					URL:           proto.String(uploaded.URL),
					DirectPath:    proto.String(uploaded.DirectPath),
					MediaKey:      uploaded.MediaKey,
					Mimetype:      proto.String(mime),
					Caption:       proto.String(req.Caption),
					FileEncSHA256: uploaded.FileEncSHA256,
					FileSHA256:    uploaded.FileSHA256,
					FileLength:    proto.Uint64(uint64(len(rawBytes))),
				},
			}
		}
	default:
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "unsupported status kind"})
		return
	}

	resp, err := sr.client.SendMessage(r.Context(), types.StatusBroadcastJID, waMsg)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": err.Error()})
		return
	}
	writeJSON(w, http.StatusOK, map[string]string{"id": resp.ID})
}

// handleChatState synchronizes mute, pin, archive, read, and star actions via WhatsApp App State (F2-06).
func (e *Engine) handleChatState(w http.ResponseWriter, r *http.Request, sr *SessionRunner, rawChatJID string) {
	if r.Method != http.MethodPost {
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return
	}
	var req struct {
		Action     string `json:"action"`
		MutedUntil *int64 `json:"muted_until"`
		Pinned     bool   `json:"pinned"`
		Archived   bool   `json:"archived"`
		Favorite   bool   `json:"favorite"`
		Locked     bool   `json:"locked"`
		Read       bool   `json:"read"`
		MessageID  string `json:"message_id"`
		Starred    bool   `json:"starred"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 64<<10)).Decode(&req); err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid json"})
		return
	}
	jid, err := parseTargetJID(rawChatJID)
	if err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": err.Error()})
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 10*time.Second)
	defer cancel()

	// Cache bendera hanya diperbarui SETELAH SendAppState berhasil;
	// sebelumnya cache berubah walau sync gagal sehingga overview
	// berikutnya mengembalikan bendera yang salah (issue 3).
	var patch appstate.PatchInfo
	var applyCache func()
	chatID := jid.ToNonAD().String()
	switch req.Action {
	case "mute":
		var mutedUntil int64
		if req.MutedUntil == nil {
			patch = appstate.BuildMute(jid, false, 0)
			mutedUntil = 0
		} else if *req.MutedUntil < 0 {
			patch = appstate.BuildMute(jid, true, 0)
			mutedUntil = -1
		} else {
			// Domain app memakai detik Unix; BuildMuteAbs mengharapkan
			// milidetik (sama seperti MuteAction). Konversi di sini.
			muteEndMs := *req.MutedUntil * 1000
			patch = appstate.BuildMuteAbs(jid, true, &muteEndMs)
			mutedUntil = *req.MutedUntil
		}
		applyCache = func() {
			e.updateChatFlagColumns(sr.name, chatID, map[string]int64{"muted_until": mutedUntil})
		}
	case "pin":
		patch = appstate.BuildPin(jid, req.Pinned)
		applyCache = func() {
			e.updateChatFlagColumns(sr.name, chatID, map[string]int64{"is_pinned": boolToInt64(req.Pinned)})
		}
	case "archive":
		patch = appstate.BuildArchive(jid, req.Archived, time.Time{}, nil)
		applyCache = func() {
			e.updateChatFlagColumns(sr.name, chatID, map[string]int64{"is_archived": boolToInt64(req.Archived)})
		}
	case "mark_read":
		patch = appstate.BuildMarkChatAsRead(jid, req.Read, time.Time{}, nil)
		if req.Read {
			applyCache = func() {
				e.updateChatFlagColumns(sr.name, chatID, map[string]int64{"unread_count": 0})
			}
		}
	case "star_message":
		patch = appstate.BuildStar(jid, types.EmptyJID, req.MessageID, false, req.Starred)
	case "favorite", "lock":
		// whatsmeow appstate does not yet expose chat lock / favorite patches (D5: local-only label).
		writeJSON(w, http.StatusOK, map[string]any{"synced": false, "localOnly": true})
		return
	default:
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "unsupported state action"})
		return
	}

	if err := sr.client.SendAppState(ctx, patch); err != nil {
		writeJSON(w, http.StatusOK, map[string]any{"synced": false, "error": err.Error()})
		return
	}
	if applyCache != nil {
		applyCache()
	}
	writeJSON(w, http.StatusOK, map[string]any{"synced": true})
}
