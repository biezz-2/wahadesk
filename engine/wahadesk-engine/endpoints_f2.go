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
		"appstate_sync":    true,
		"labels_sync":      false,
		"group_info":       true,
		"communities":      true,
		"status_post":      true,
		"receipts_ack":     true,
		"calls_audio_1to1": false,
		"calls_video_1to1": false,
		"calls_group":      false,
		"remote_waha":      false,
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
	if sr.client.Store.ID != nil {
		myJID = sr.client.Store.ID.ToNonAD().String()
	}
	amAdmin := false
	for _, p := range info.Participants {
		pjid := p.JID.ToNonAD().String()
		phoneSrc := pjid
		if !p.PhoneNumber.IsEmpty() {
			phoneSrc = p.PhoneNumber.ToNonAD().String()
		}
		name := p.DisplayName
		if name == "" {
			name = e.resolveChatName(sr, pjid, "")
		}
		isAdmin := p.IsAdmin || p.IsSuperAdmin
		if myJID != "" && pjid == myJID && isAdmin {
			amAdmin = true
		}
		members = append(members, map[string]any{
			"jid":      pjid,
			"name":     name,
			"phone":    formatPhoneFromJID(phoneSrc),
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

	pcount := info.ParticipantCount
	if pcount == 0 {
		pcount = len(members)
	}

	writeJSON(w, http.StatusOK, map[string]any{
		"chat_id":           info.JID.ToNonAD().String(),
		"name":              info.Name,
		"description":       info.Topic,
		"community_jid":     communityJID,
		"community_name":    communityName,
		"participant_count": pcount,
		"members":           members,
		"is_announcement":   info.IsDefaultSubGroup,
		"can_add_group":     amAdmin,
	})
}

// handleCommunities enumerates joined WhatsApp Communities and their subgroups (F2-06).
func (e *Engine) handleCommunities(w http.ResponseWriter, r *http.Request, sr *SessionRunner) {
	if r.Method != http.MethodGet {
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 15*time.Second)
	defer cancel()
	groups, err := sr.client.GetJoinedGroups(ctx)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": err.Error()})
		return
	}

	type commBuilder struct {
		jid          string
		name         string
		desc         string
		announcement string
		joined       []string
		joinable     []map[string]any
	}
	comms := make(map[string]*commBuilder)
	joinedSet := make(map[string]struct{})

	for _, g := range groups {
		gid := g.JID.ToNonAD().String()
		joinedSet[gid] = struct{}{}
		if g.IsParent {
			comms[gid] = &commBuilder{
				jid:  gid,
				name: g.Name,
				desc: g.Topic,
			}
		}
	}
	for _, g := range groups {
		if !g.LinkedParentJID.IsEmpty() {
			pjid := g.LinkedParentJID.ToNonAD().String()
			cb, ok := comms[pjid]
			if !ok {
				cb = &commBuilder{jid: pjid, name: pjid}
				comms[pjid] = cb
			}
			gid := g.JID.ToNonAD().String()
			if g.IsDefaultSubGroup {
				cb.announcement = gid
			} else {
				cb.joined = append(cb.joined, gid)
			}
		}
	}

	out := make([]map[string]any, 0, len(comms))
	for _, cb := range comms {
		if pjid, perr := types.ParseJID(cb.jid); perr == nil {
			if subs, serr := sr.client.GetSubGroups(ctx, pjid); serr == nil {
				for _, sg := range subs {
					sgid := sg.JID.ToNonAD().String()
					if _, already := joinedSet[sgid]; !already && !sg.IsDefaultSubGroup {
						cb.joinable = append(cb.joinable, map[string]any{
							"chat_id":           sgid,
							"name":              sg.Name,
							"description":       "",
							"community_jid":     cb.jid,
							"community_name":    cb.name,
							"participant_count": 0,
							"members":           []any{},
							"is_announcement":   false,
							"can_add_group":     false,
						})
					}
				}
			}
		}
		var ann any = nil
		if cb.announcement != "" {
			ann = cb.announcement
		}
		if cb.joined == nil {
			cb.joined = []string{}
		}
		if cb.joinable == nil {
			cb.joinable = []map[string]any{}
		}
		out = append(out, map[string]any{
			"jid":                cb.jid,
			"name":               cb.name,
			"description":        cb.desc,
			"announcement_jid":   ann,
			"joined_subgroups":   cb.joined,
			"joinable_subgroups": cb.joinable,
		})
	}
	writeJSON(w, http.StatusOK, out)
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
