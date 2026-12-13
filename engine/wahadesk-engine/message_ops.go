package main

// Operasi pesan embedded: edit, hapus untuk semua / untuk saya,
// teruskan asli, semat, polling, lokasi, kontak, GIF (MP4 GifPlayback).
// Route mengikuti bentuk WAHA resmi sejauh ada; delete-for-me dan
// forward embedded adalah ekstensi lokal yang jujur bila gagal.

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"net/http"
	"strings"
	"time"

	"go.mau.fi/whatsmeow/appstate"
	waCommon "go.mau.fi/whatsmeow/proto/waCommon"
	waE2E "go.mau.fi/whatsmeow/proto/waE2E"
	"go.mau.fi/whatsmeow/proto/waSyncAction"
	"go.mau.fi/whatsmeow/types"
	"google.golang.org/protobuf/proto"
)

var pinDurations = map[int64]bool{86400: true, 604800: true, 2592000: true}

const maxPinnedPerChat = 3
const editWindowSecs = 15 * 60

type cachedMessage struct {
	chatID          string
	fromJID         string
	fromMe          bool
	body            string
	msgType         string
	mime            string
	filename        string
	protoB64        string
	timestamp       int64
	isRevoked       bool
	forwardingScore int64
}

func (e *Engine) lookupCachedMessage(sessionName, msgID string) *cachedMessage {
	if e.cacheDB == nil || msgID == "" {
		return nil
	}
	var c cachedMessage
	var fromMe, revoked int
	err := e.cacheDB.QueryRow(`
		SELECT chat_id, from_jid, from_me, body, msg_type, media_mime, media_filename,
		       media_proto_b64, timestamp, COALESCE(is_revoked,0), COALESCE(forwarding_score,0)
		FROM messages WHERE session_name = ? AND message_id = ?
	`, sessionName, msgID).Scan(&c.chatID, &c.fromJID, &fromMe, &c.body, &c.msgType,
		&c.mime, &c.filename, &c.protoB64, &c.timestamp, &revoked, &c.forwardingScore)
	if err != nil {
		return nil
	}
	c.fromMe = fromMe != 0
	c.isRevoked = revoked != 0
	return &c
}

// sendWhatsAppMessage adalah jahitan uji: fake di test, client nyata di produksi.
func (e *Engine) sendWhatsAppMessage(ctx context.Context, sr *SessionRunner, chatJID types.JID, msg *waE2E.Message) (string, int64, error) {
	if e.msgOpsSend != nil {
		return e.msgOpsSend(ctx, sr, chatJID, msg)
	}
	if sr == nil || sr.client == nil {
		return "", 0, fmt.Errorf("sesi WhatsApp belum terhubung")
	}
	resp, err := sr.client.SendMessage(ctx, chatJID, msg)
	if err != nil {
		return "", 0, err
	}
	return resp.ID, resp.Timestamp.Unix(), nil
}

func (e *Engine) sendAppStatePatch(ctx context.Context, sr *SessionRunner, patch appstate.PatchInfo) error {
	if e.msgOpsAppState != nil {
		return e.msgOpsAppState(ctx, sr, patch)
	}
	if sr == nil || sr.client == nil {
		return fmt.Errorf("sesi WhatsApp belum terhubung")
	}
	return sr.client.SendAppState(ctx, patch)
}

func ownJIDOf(sr *SessionRunner) string {
	if sr != nil && sr.client != nil && sr.client.Store.ID != nil {
		return sr.client.Store.ID.ToNonAD().String()
	}
	return ""
}

func decodeJSON(w http.ResponseWriter, r *http.Request, v any) bool {
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(v); err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid json"})
		return false
	}
	return true
}

func opError(w http.ResponseWriter, status int, msg string) {
	writeJSON(w, status, map[string]string{"error": msg})
}

// handleMessageOpsRoute: chats/{chatId}/messages/{messageId}[/{action}]
func (e *Engine) handleMessageOpsRoute(w http.ResponseWriter, r *http.Request, sr *SessionRunner, sub string) {
	rest := strings.TrimPrefix(sub, "chats/")
	idx := strings.Index(rest, "/messages/")
	if idx <= 0 {
		opError(w, http.StatusNotFound, "endpoint not found")
		return
	}
	rawChatID := rest[:idx]
	tail := rest[idx+len("/messages/"):]
	msgID := tail
	action := ""
	if slash := strings.IndexByte(tail, '/'); slash >= 0 {
		msgID = tail[:slash]
		action = tail[slash+1:]
	}
	if msgID == "" {
		opError(w, http.StatusBadRequest, "messageId kosong")
		return
	}
	chatJID, err := parseTargetJID(e.canonicalChatID(sr, rawChatID))
	if err != nil {
		opError(w, http.StatusBadRequest, err.Error())
		return
	}
	chatID := e.canonicalChatID(sr, chatJID.ToNonAD().String())
	switch {
	case action == "" && r.Method == http.MethodPut:
		e.handleEditMessage(w, r, sr, chatJID, chatID, msgID)
	case action == "" && r.Method == http.MethodDelete:
		e.handleRevokeMessage(w, r, sr, chatJID, chatID, msgID)
	case action == "delete-for-me" && r.Method == http.MethodPost:
		e.handleDeleteForMe(w, r, sr, chatJID, chatID, msgID)
	case action == "pin" && r.Method == http.MethodPost:
		e.handlePinMessage(w, r, sr, chatJID, chatID, msgID, true)
	case action == "unpin" && r.Method == http.MethodPost:
		e.handlePinMessage(w, r, sr, chatJID, chatID, msgID, false)
	default:
		opError(w, http.StatusMethodNotAllowed, "method/action not allowed")
	}
}

func (e *Engine) handleEditMessage(w http.ResponseWriter, r *http.Request, sr *SessionRunner, chatJID types.JID, chatID, msgID string) {
	var req struct {
		Text string `json:"text"`
	}
	if !decodeJSON(w, r, &req) {
		return
	}
	text := strings.TrimSpace(req.Text)
	if text == "" {
		opError(w, http.StatusBadRequest, "teks edit tidak boleh kosong")
		return
	}
	cached := e.lookupCachedMessage(sr.name, msgID)
	if cached == nil {
		opError(w, http.StatusNotFound, "pesan tidak ditemukan di cache engine; edit tidak bisa diverifikasi")
		return
	}
	if !cached.fromMe {
		opError(w, http.StatusForbidden, "hanya pesan sendiri yang bisa diedit")
		return
	}
	if cached.msgType != "text" {
		opError(w, http.StatusBadRequest, "hanya pesan teks yang bisa diedit")
		return
	}
	if cached.isRevoked {
		opError(w, http.StatusConflict, "pesan sudah dihapus")
		return
	}
	if cached.timestamp > 0 && time.Now().Unix()-cached.timestamp > editWindowSecs {
		opError(w, http.StatusConflict, "batas edit 15 menit sudah lewat")
		return
	}
	var out *waE2E.Message
	if sr.client != nil && e.msgOpsSend == nil {
		out = sr.client.BuildEdit(chatJID, types.MessageID(msgID), &waE2E.Message{Conversation: proto.String(text)})
	} else {
		out = &waE2E.Message{EditedMessage: &waE2E.FutureProofMessage{Message: &waE2E.Message{
			ProtocolMessage: &waE2E.ProtocolMessage{
				Key:           &waCommon.MessageKey{FromMe: proto.Bool(true), ID: proto.String(msgID), RemoteJID: proto.String(chatID)},
				Type:          waE2E.ProtocolMessage_MESSAGE_EDIT.Enum(),
				EditedMessage: &waE2E.Message{Conversation: proto.String(text)},
				TimestampMS:   proto.Int64(time.Now().UnixMilli()),
			},
		}}}
	}
	actionID, _, err := e.sendWhatsAppMessage(r.Context(), sr, chatJID, out)
	if err != nil {
		opError(w, http.StatusBadGateway, "gagal mengedit pesan: "+err.Error())
		return
	}
	_, _ = e.cacheDB.Exec(`UPDATE messages SET body = ?, is_edited = 1 WHERE session_name = ? AND message_id = ?`, text, sr.name, msgID)
	e.broadcast(wsEnvelope{ID: actionID, Event: "message.edited", Session: sr.name, Payload: map[string]any{
		"id": actionID, "editedMessageId": msgID, "body": text, "chatId": chatID,
	}})
	writeJSON(w, http.StatusOK, map[string]any{"status": "ok", "id": actionID, "editedMessageId": msgID})
}

func (e *Engine) handleRevokeMessage(w http.ResponseWriter, r *http.Request, sr *SessionRunner, chatJID types.JID, chatID, msgID string) {
	cached := e.lookupCachedMessage(sr.name, msgID)
	if cached == nil {
		opError(w, http.StatusNotFound, "pesan tidak ditemukan di cache engine; hapus tidak bisa diverifikasi")
		return
	}
	if cached.isRevoked {
		opError(w, http.StatusConflict, "pesan sudah dihapus untuk semua")
		return
	}
	isGroup := strings.HasSuffix(chatID, "@g.us")
	sender := types.EmptyJID
	if !cached.fromMe {
		if !isGroup {
			opError(w, http.StatusForbidden, "hanya pesan sendiri yang bisa dihapus untuk semua di chat pribadi")
			return
		}
		parsed, err := parseTargetJID(cached.fromJID)
		if err != nil || cached.fromJID == "" {
			opError(w, http.StatusBadRequest, "pengirim pesan grup tidak diketahui; hapus admin tidak bisa dilakukan")
			return
		}
		sender = parsed.ToNonAD()
	}
	var out *waE2E.Message
	if sr.client != nil && e.msgOpsSend == nil {
		out = sr.client.BuildRevoke(chatJID, sender, types.MessageID(msgID))
	} else {
		key := &waCommon.MessageKey{FromMe: proto.Bool(cached.fromMe), ID: proto.String(msgID), RemoteJID: proto.String(chatID)}
		if !sender.IsEmpty() {
			key.Participant = proto.String(sender.String())
		}
		out = &waE2E.Message{ProtocolMessage: &waE2E.ProtocolMessage{
			Type: waE2E.ProtocolMessage_REVOKE.Enum(), Key: key,
		}}
	}
	actionID, _, err := e.sendWhatsAppMessage(r.Context(), sr, chatJID, out)
	if err != nil {
		opError(w, http.StatusBadGateway, "gagal menghapus pesan untuk semua (mungkin bukan admin grup): "+err.Error())
		return
	}
	_, _ = e.cacheDB.Exec(`UPDATE messages SET is_revoked = 1 WHERE session_name = ? AND message_id = ?`, sr.name, msgID)
	e.broadcast(wsEnvelope{ID: actionID, Event: "message.revoked", Session: sr.name, Payload: map[string]any{
		"revokedMessageId": msgID, "chatId": chatID, "after": map[string]any{"id": actionID},
	}})
	writeJSON(w, http.StatusOK, map[string]any{"status": "ok", "id": actionID, "revokedMessageId": msgID})
}

func buildDeleteForMePatch(chatID, msgID string, fromMe bool) appstate.PatchInfo {
	fromMeFlag := "0"
	if fromMe {
		fromMeFlag = "1"
	}
	return appstate.PatchInfo{
		Type: appstate.WAPatchRegularHigh,
		Mutations: []appstate.MutationInfo{{
			Index:   []string{appstate.IndexDeleteMessageForMe, chatID, msgID, fromMeFlag, "0"},
			Version: 3,
			Value: &waSyncAction.SyncActionValue{
				DeleteMessageForMeAction: &waSyncAction.DeleteMessageForMeAction{
					DeleteMedia: proto.Bool(false),
				},
			},
		}},
	}
}

func (e *Engine) handleDeleteForMe(w http.ResponseWriter, r *http.Request, sr *SessionRunner, chatJID types.JID, chatID, msgID string) {
	cached := e.lookupCachedMessage(sr.name, msgID)
	fromMe := cached != nil && cached.fromMe
	if err := e.sendAppStatePatch(r.Context(), sr, buildDeleteForMePatch(chatID, msgID, fromMe)); err != nil {
		opError(w, http.StatusBadGateway, "permintaan hapus untuk saya gagal dikirim: "+err.Error())
		return
	}
	_, _ = e.cacheDB.Exec(`UPDATE messages SET deleted_for_me = 1 WHERE session_name = ? AND message_id = ?`, sr.name, msgID)
	e.broadcast(wsEnvelope{ID: "delete-for-me-" + msgID, Event: "message.delete_for_me", Session: sr.name, Payload: map[string]any{
		"messageId": msgID, "chatId": chatID,
	}})
	// Sinkron app-state ke perangkat lain tidak terjamin seketika.
	writeJSON(w, http.StatusOK, map[string]any{"status": "ok", "syncGuaranteed": false})
}

func (e *Engine) handlePinMessage(w http.ResponseWriter, r *http.Request, sr *SessionRunner, chatJID types.JID, chatID, msgID string, pin bool) {
	var req struct {
		Duration int64 `json:"duration"`
	}
	_ = json.NewDecoder(http.MaxBytesReader(w, r.Body, 64<<10)).Decode(&req)
	if pin && !pinDurations[req.Duration] {
		opError(w, http.StatusBadRequest, "durasi semat harus 86400, 604800, atau 2592000 detik")
		return
	}
	cached := e.lookupCachedMessage(sr.name, msgID)
	if cached == nil {
		opError(w, http.StatusNotFound, "pesan tidak ditemukan di cache engine")
		return
	}
	now := time.Now().Unix()
	if pin {
		var count int64
		var already int64
		_ = e.cacheDB.QueryRow(`SELECT COUNT(*) FROM messages WHERE session_name=? AND chat_id=? AND pinned_until IS NOT NULL AND pinned_until > ?`, sr.name, chatID, now).Scan(&count)
		_ = e.cacheDB.QueryRow(`SELECT COUNT(*) FROM messages WHERE session_name=? AND message_id=? AND pinned_until IS NOT NULL AND pinned_until > ?`, sr.name, msgID, now).Scan(&already)
		if already == 0 && count >= maxPinnedPerChat {
			opError(w, http.StatusConflict, "maksimal 3 pesan tersemat per chat")
			return
		}
	}
	key := &waCommon.MessageKey{FromMe: proto.Bool(cached.fromMe), ID: proto.String(msgID), RemoteJID: proto.String(chatID)}
	if strings.HasSuffix(chatID, "@g.us") && cached.fromJID != "" {
		if parsed, err := parseTargetJID(cached.fromJID); err == nil {
			key.Participant = proto.String(parsed.ToNonAD().String())
		}
	}
	typ := waE2E.PinInChatMessage_PIN_FOR_ALL
	if !pin {
		typ = waE2E.PinInChatMessage_UNPIN_FOR_ALL
	}
	out := &waE2E.Message{
		PinInChatMessage: &waE2E.PinInChatMessage{
			Key: key, Type: typ.Enum(), SenderTimestampMS: proto.Int64(time.Now().UnixMilli()),
		},
	}
	if pin {
		out.MessageContextInfo = &waE2E.MessageContextInfo{
			MessageAddOnDurationInSecs: proto.Uint32(uint32(req.Duration)),
		}
	}
	actionID, _, err := e.sendWhatsAppMessage(r.Context(), sr, chatJID, out)
	if err != nil {
		opError(w, http.StatusBadGateway, "gagal menyematkan pesan: "+err.Error())
		return
	}
	var pinnedUntil any
	if pin {
		pinnedUntil = now + req.Duration
	}
	_, _ = e.cacheDB.Exec(`UPDATE messages SET pinned_until = ? WHERE session_name = ? AND message_id = ?`, pinnedUntil, sr.name, msgID)
	e.broadcast(wsEnvelope{ID: actionID, Event: "message.pinned", Session: sr.name, Payload: map[string]any{
		"id": actionID, "messageId": msgID, "chatId": chatID, "pinnedUntil": pinnedUntil,
	}})
	writeJSON(w, http.StatusOK, map[string]any{"status": "ok", "id": actionID, "pinnedUntil": pinnedUntil})
}

// setForwardedContext menandai ContextInfo.IsForwarded pada sub-pesan.
func setForwardedContext(msg *waE2E.Message, score uint32) {
	ci := &waE2E.ContextInfo{IsForwarded: proto.Bool(true), ForwardingScore: proto.Uint32(score)}
	switch {
	case msg.GetExtendedTextMessage() != nil:
		msg.ExtendedTextMessage.ContextInfo = ci
	case msg.GetImageMessage() != nil:
		msg.ImageMessage.ContextInfo = ci
	case msg.GetVideoMessage() != nil:
		msg.VideoMessage.ContextInfo = ci
	case msg.GetDocumentMessage() != nil:
		msg.DocumentMessage.ContextInfo = ci
	case msg.GetAudioMessage() != nil:
		msg.AudioMessage.ContextInfo = ci
	case msg.GetStickerMessage() != nil:
		msg.StickerMessage.ContextInfo = ci
	case msg.GetLocationMessage() != nil:
		msg.LocationMessage.ContextInfo = ci
	case msg.GetContactMessage() != nil:
		msg.ContactMessage.ContextInfo = ci
	case msg.GetPollCreationMessage() != nil:
		msg.PollCreationMessage.ContextInfo = ci
	}
}

func (e *Engine) handleForwardMessage(w http.ResponseWriter, r *http.Request, sr *SessionRunner) {
	var req struct {
		ChatID       string `json:"chatId"`       // tujuan
		SourceChatID string `json:"sourceChatId"` // asal (embedded)
		MessageID    string `json:"messageId"`
	}
	if !decodeJSON(w, r, &req) {
		return
	}
	destJID, err := parseTargetJID(req.ChatID)
	if err != nil {
		opError(w, http.StatusBadRequest, err.Error())
		return
	}
	destID := e.canonicalChatID(sr, destJID.ToNonAD().String())
	cached := e.lookupCachedMessage(sr.name, req.MessageID)
	if cached == nil {
		opError(w, http.StatusNotFound, "pesan asal tidak ditemukan di cache engine; teruskan asli tidak bisa dilakukan")
		return
	}
	if cached.isRevoked {
		opError(w, http.StatusConflict, "pesan yang sudah dihapus tidak bisa diteruskan")
		return
	}
	score := uint32(cached.forwardingScore + 1)
	if score < 1 {
		score = 1
	}
	var out *waE2E.Message
	if cached.msgType == "text" {
		out = &waE2E.Message{ExtendedTextMessage: &waE2E.ExtendedTextMessage{Text: proto.String(cached.body)}}
	} else {
		out = quotedMessageFromProto(cached.msgType, cached.protoB64)
		if out == nil {
			opError(w, http.StatusConflict, "proto media pesan lama tidak tersimpan; teruskan asli tidak tersedia untuk pesan ini")
			return
		}
	}
	setForwardedContext(out, score)
	actionID, ts, err := e.sendWhatsAppMessage(r.Context(), sr, destJID, out)
	if err != nil {
		opError(w, http.StatusBadGateway, "gagal meneruskan pesan: "+err.Error())
		return
	}
	if ts == 0 {
		ts = time.Now().Unix()
	}
	em := extractedMedia{
		msgType: cached.msgType, body: cached.body, mime: cached.mime,
		filename: cached.filename, protoB64: cached.protoB64,
		isForwarded: true, forwardingScore: int64(score),
	}
	name := e.resolveChatName(sr, destID, "")
	from := ownJIDOf(sr)
	if from == "" {
		from = destID
	}
	e.saveMessage(sr.name, actionID, destID, name, from, destID, true, em, ts, -1, -1, -1, 0)
	writeJSON(w, http.StatusOK, map[string]any{"status": "ok", "id": actionID})
}

func (e *Engine) handleSendPoll(w http.ResponseWriter, r *http.Request, sr *SessionRunner) {
	var req struct {
		ChatID string `json:"chatId"`
		Poll   struct {
			Name            string   `json:"name"`
			Options         []string `json:"options"`
			MultipleAnswers bool     `json:"multipleAnswers"`
		} `json:"poll"`
		Name            string   `json:"name"`
		Options         []string `json:"options"`
		MultipleAnswers bool     `json:"multipleAnswers"`
	}
	if !decodeJSON(w, r, &req) {
		return
	}
	name := strings.TrimSpace(req.Poll.Name)
	options := req.Poll.Options
	multiple := req.Poll.MultipleAnswers
	if name == "" {
		name = strings.TrimSpace(req.Name)
		options = req.Options
		multiple = req.MultipleAnswers
	}
	clean := make([]string, 0, len(options))
	seen := map[string]bool{}
	for _, o := range options {
		o = strings.TrimSpace(o)
		if o == "" || seen[strings.ToLower(o)] {
			continue
		}
		seen[strings.ToLower(o)] = true
		clean = append(clean, o)
	}
	if name == "" || len(clean) < 2 || len(clean) > 12 {
		opError(w, http.StatusBadRequest, "polling butuh pertanyaan dan 2-12 pilihan berbeda")
		return
	}
	chatJID, err := parseTargetJID(req.ChatID)
	if err != nil {
		opError(w, http.StatusBadRequest, err.Error())
		return
	}
	selectable := 1
	if multiple {
		selectable = 0
	}
	var out *waE2E.Message
	if sr.client != nil && e.msgOpsSend == nil {
		out = sr.client.BuildPollCreation(name, clean, selectable)
	} else {
		opts := make([]*waE2E.PollCreationMessage_Option, len(clean))
		for i, o := range clean {
			opts[i] = &waE2E.PollCreationMessage_Option{OptionName: proto.String(o)}
		}
		out = &waE2E.Message{PollCreationMessage: &waE2E.PollCreationMessage{
			Name: proto.String(name), Options: opts,
			SelectableOptionsCount: proto.Uint32(uint32(selectable)),
		}}
	}
	e.sendAndSave(w, r, sr, chatJID, out, pollBody(name, clean, selectable))
}

func pollBody(name string, options []string, selectable int) extractedMedia {
	kind := "Pilih satu"
	if selectable == 0 {
		kind = "Pilih beberapa"
	}
	lines := []string{"[Polling] " + name, kind}
	for _, o := range options {
		lines = append(lines, "• "+o)
	}
	return extractedMedia{msgType: "poll", body: strings.Join(lines, "\n")}
}

func (e *Engine) handleSendLocation(w http.ResponseWriter, r *http.Request, sr *SessionRunner) {
	var req struct {
		ChatID    string  `json:"chatId"`
		Latitude  float64 `json:"latitude"`
		Longitude float64 `json:"longitude"`
		Title     string  `json:"title"`
		Name      string  `json:"name"`
		Address   string  `json:"address"`
	}
	if !decodeJSON(w, r, &req) {
		return
	}
	if req.Latitude < -90 || req.Latitude > 90 || req.Longitude < -180 || req.Longitude > 180 {
		opError(w, http.StatusBadRequest, "koordinat lokasi di luar rentang")
		return
	}
	chatJID, err := parseTargetJID(req.ChatID)
	if err != nil {
		opError(w, http.StatusBadRequest, err.Error())
		return
	}
	name := strings.TrimSpace(req.Title)
	if name == "" {
		name = strings.TrimSpace(req.Name)
	}
	out := &waE2E.Message{LocationMessage: &waE2E.LocationMessage{
		DegreesLatitude:  proto.Float64(req.Latitude),
		DegreesLongitude: proto.Float64(req.Longitude),
		Name:             proto.String(name),
		Address:          proto.String(strings.TrimSpace(req.Address)),
	}}
	body := fmt.Sprintf("[Lokasi] %.6f, %.6f", req.Latitude, req.Longitude)
	if name != "" {
		body = "[Lokasi] " + name + "\n" + fmt.Sprintf("%.6f, %.6f", req.Latitude, req.Longitude)
	}
	e.sendAndSave(w, r, sr, chatJID, out, extractedMedia{msgType: "location", body: body})
}

func vcardFor(name, phone string) string {
	digits := ""
	for _, c := range phone {
		if c >= '0' && c <= '9' {
			digits += string(c)
		}
	}
	return "BEGIN:VCARD\nVERSION:3.0\nFN:" + name + "\nTEL;type=CELL;waid=" + digits + ":+" + digits + "\nEND:VCARD"
}

func (e *Engine) handleSendContact(w http.ResponseWriter, r *http.Request, sr *SessionRunner) {
	var req struct {
		ChatID   string `json:"chatId"`
		Contacts []struct {
			FullName    string `json:"fullName"`
			PhoneNumber string `json:"phoneNumber"`
		} `json:"contacts"`
		FullName    string `json:"fullName"`
		PhoneNumber string `json:"phoneNumber"`
	}
	if !decodeJSON(w, r, &req) {
		return
	}
	name, phone := strings.TrimSpace(req.FullName), strings.TrimSpace(req.PhoneNumber)
	if len(req.Contacts) > 0 {
		name = strings.TrimSpace(req.Contacts[0].FullName)
		phone = strings.TrimSpace(req.Contacts[0].PhoneNumber)
	}
	digits := ""
	for _, c := range phone {
		if c >= '0' && c <= '9' {
			digits += string(c)
		}
	}
	if name == "" || len(digits) < 7 || len(digits) > 15 {
		opError(w, http.StatusBadRequest, "kontak butuh nama dan nomor 7-15 digit")
		return
	}
	chatJID, err := parseTargetJID(req.ChatID)
	if err != nil {
		opError(w, http.StatusBadRequest, err.Error())
		return
	}
	vcard := vcardFor(name, digits)
	out := &waE2E.Message{ContactMessage: &waE2E.ContactMessage{
		DisplayName: proto.String(name), Vcard: proto.String(vcard),
	}}
	body := "[Kontak] " + name + "\n+" + digits + "\n" + vcard
	e.sendAndSave(w, r, sr, chatJID, out, extractedMedia{msgType: "contact", body: body})
}

// sendAndSave mengirim lalu menyimpan proto sub-pesan agar bisa diteruskan.
func (e *Engine) sendAndSave(w http.ResponseWriter, r *http.Request, sr *SessionRunner, chatJID types.JID, out *waE2E.Message, em extractedMedia) {
	actionID, ts, err := e.sendWhatsAppMessage(r.Context(), sr, chatJID, out)
	if err != nil {
		opError(w, http.StatusBadGateway, "gagal mengirim: "+err.Error())
		return
	}
	if ts == 0 {
		ts = time.Now().Unix()
	}
	if em.protoB64 == "" {
		em.protoB64 = subMessageProtoB64(out)
	}
	chatID := e.canonicalChatID(sr, chatJID.ToNonAD().String())
	name := e.resolveChatName(sr, chatID, "")
	from := ownJIDOf(sr)
	if from == "" {
		from = chatID
	}
	e.saveMessage(sr.name, actionID, chatID, name, from, chatID, true, em, ts, -1, -1, -1, 0)
	writeJSON(w, http.StatusOK, map[string]any{"status": "ok", "id": actionID})
}

func subMessageProtoB64(msg *waE2E.Message) string {
	var sub proto.Message
	switch {
	case msg.GetPollCreationMessage() != nil:
		sub = msg.GetPollCreationMessage()
	case msg.GetLocationMessage() != nil:
		sub = msg.GetLocationMessage()
	case msg.GetContactMessage() != nil:
		sub = msg.GetContactMessage()
	case msg.GetImageMessage() != nil:
		sub = msg.GetImageMessage()
	case msg.GetVideoMessage() != nil:
		sub = msg.GetVideoMessage()
	case msg.GetDocumentMessage() != nil:
		sub = msg.GetDocumentMessage()
	case msg.GetAudioMessage() != nil:
		sub = msg.GetAudioMessage()
	case msg.GetStickerMessage() != nil:
		sub = msg.GetStickerMessage()
	default:
		return ""
	}
	b, err := proto.Marshal(sub)
	if err != nil {
		return ""
	}
	return base64.StdEncoding.EncodeToString(b)
}

// contextInfoOf mengambil ContextInfo dari sub-pesan apa pun.
func contextInfoOf(m *waE2E.Message) *waE2E.ContextInfo {
	if m == nil {
		return nil
	}
	switch {
	case m.GetExtendedTextMessage() != nil:
		return m.GetExtendedTextMessage().GetContextInfo()
	case m.GetImageMessage() != nil:
		return m.GetImageMessage().GetContextInfo()
	case m.GetVideoMessage() != nil:
		return m.GetVideoMessage().GetContextInfo()
	case m.GetDocumentMessage() != nil:
		return m.GetDocumentMessage().GetContextInfo()
	case m.GetAudioMessage() != nil:
		return m.GetAudioMessage().GetContextInfo()
	case m.GetStickerMessage() != nil:
		return m.GetStickerMessage().GetContextInfo()
	case m.GetLocationMessage() != nil:
		return m.GetLocationMessage().GetContextInfo()
	case m.GetContactMessage() != nil:
		return m.GetContactMessage().GetContextInfo()
	case m.GetPollCreationMessage() != nil:
		return m.GetPollCreationMessage().GetContextInfo()
	}
	return nil
}

func forwardedOf(m *waE2E.Message) (bool, int64) {
	ci := contextInfoOf(m)
	if ci == nil {
		return false, 0
	}
	score := int64(ci.GetForwardingScore())
	return ci.GetIsForwarded() || score > 0, score
}

// protocolAction mengenali edit/revoke/pin masuk. Mengembalikan true bila
// event sudah ditangani sebagai aksi (bukan bubble baru).
func (e *Engine) protocolAction(r *SessionRunner, chatID, actionID string, m *waE2E.Message, ts int64) bool {
	if m == nil {
		return false
	}
	// Edit: EditedMessage{ProtocolMessage MESSAGE_EDIT}
	if edited := m.GetEditedMessage(); edited != nil {
		pm := edited.GetMessage().GetProtocolMessage()
		if pm != nil && pm.GetType() == waE2E.ProtocolMessage_MESSAGE_EDIT {
			target := pm.GetKey().GetID()
			inner := extractMessageAndMedia(pm.GetEditedMessage())
			if target != "" && inner.body != "" {
				_, _ = e.cacheDB.Exec(`UPDATE messages SET body=?, is_edited=1 WHERE session_name=? AND message_id=? AND COALESCE(is_revoked,0)=0`, inner.body, r.name, target)
				e.broadcast(wsEnvelope{ID: actionID, Event: "message.edited", Session: r.name, Payload: map[string]any{
					"id": actionID, "editedMessageId": target, "body": inner.body, "chatId": chatID,
				}})
			}
			return true
		}
	}
	if pm := m.GetProtocolMessage(); pm != nil {
		switch pm.GetType() {
		case waE2E.ProtocolMessage_REVOKE:
			target := pm.GetKey().GetID()
			if target != "" {
				_, _ = e.cacheDB.Exec(`UPDATE messages SET is_revoked=1 WHERE session_name=? AND message_id=?`, r.name, target)
				e.broadcast(wsEnvelope{ID: actionID, Event: "message.revoked", Session: r.name, Payload: map[string]any{
					"revokedMessageId": target, "chatId": chatID, "after": map[string]any{"id": actionID},
				}})
			}
			return true
		case waE2E.ProtocolMessage_MESSAGE_EDIT:
			target := pm.GetKey().GetID()
			inner := extractMessageAndMedia(pm.GetEditedMessage())
			if target != "" && inner.body != "" {
				_, _ = e.cacheDB.Exec(`UPDATE messages SET body=?, is_edited=1 WHERE session_name=? AND message_id=? AND COALESCE(is_revoked,0)=0`, inner.body, r.name, target)
				e.broadcast(wsEnvelope{ID: actionID, Event: "message.edited", Session: r.name, Payload: map[string]any{
					"id": actionID, "editedMessageId": target, "body": inner.body, "chatId": chatID,
				}})
			}
			return true
		}
	}
	if pin := m.GetPinInChatMessage(); pin != nil {
		target := pin.GetKey().GetID()
		if target == "" {
			return true
		}
		var pinnedUntil any
		if pin.GetType() == waE2E.PinInChatMessage_PIN_FOR_ALL {
			dur := int64(0)
			if mci := m.GetMessageContextInfo(); mci != nil {
				dur = int64(mci.GetMessageAddOnDurationInSecs())
			}
			if !pinDurations[dur] {
				dur = 604800
			}
			base := ts
			if base == 0 {
				base = time.Now().Unix()
			}
			pinnedUntil = base + dur
		}
		_, _ = e.cacheDB.Exec(`UPDATE messages SET pinned_until=? WHERE session_name=? AND message_id=?`, pinnedUntil, r.name, target)
		e.broadcast(wsEnvelope{ID: actionID, Event: "message.pinned", Session: r.name, Payload: map[string]any{
			"id": actionID, "messageId": target, "chatId": chatID, "pinnedUntil": pinnedUntil,
		}})
		return true
	}
	return false
}

// pollOf mengenali varian PollCreationMessage V1/V2/V3/V5.
func pollOf(m *waE2E.Message) *waE2E.PollCreationMessage {
	if m == nil {
		return nil
	}
	for _, p := range []*waE2E.PollCreationMessage{
		m.GetPollCreationMessage(), m.GetPollCreationMessageV2(),
		m.GetPollCreationMessageV3(), m.GetPollCreationMessageV5(),
	} {
		if p != nil {
			return p
		}
	}
	return nil
}

// extractMessageAndMedia membungkus ekstraksi lama: polling dikenali,
// lokasi membawa koordinat, kontak membawa vCard, forwarded diekstrak.
func extractMessageAndMedia(m *waE2E.Message) extractedMedia {
	if m == nil {
		return extractedMedia{}
	}
	unwrapped := unwrapEphemeral(m)
	if poll := pollOf(unwrapped); poll != nil {
		b, _ := proto.Marshal(poll)
		options := make([]string, 0, len(poll.GetOptions()))
		for _, o := range poll.GetOptions() {
			options = append(options, o.GetOptionName())
		}
		em := pollBody(poll.GetName(), options, int(poll.GetSelectableOptionsCount()))
		em.protoB64 = base64.StdEncoding.EncodeToString(b)
		em.ephemeralSecs = extractEphemeralSeconds(m)
		em.quotedID, em.quotedSender, em.quotedBody = extractContextQuote(poll.GetContextInfo())
		em.isForwarded, em.forwardingScore = forwardedOf(unwrapped)
		return em
	}
	em := extractMessageAndMediaInner(m)
	if em.msgType == "location" && em.protoB64 != "" {
		if raw, err := base64.StdEncoding.DecodeString(em.protoB64); err == nil {
			loc := &waE2E.LocationMessage{}
			if proto.Unmarshal(raw, loc) == nil {
				name := loc.GetName()
				if name == "" {
					name = loc.GetAddress()
				}
				if loc.GetDegreesLatitude() != 0 || loc.GetDegreesLongitude() != 0 {
					coords := fmt.Sprintf("%.6f, %.6f", loc.GetDegreesLatitude(), loc.GetDegreesLongitude())
					if name != "" {
						em.body = "[Lokasi] " + name + "\n" + coords
					} else {
						em.body = "[Lokasi] " + coords
					}
				} else if name != "" {
					em.body = "[Lokasi] " + name
				}
			}
		}
	}
	if em.msgType == "contact" && em.protoB64 != "" {
		if raw, err := base64.StdEncoding.DecodeString(em.protoB64); err == nil {
			contact := &waE2E.ContactMessage{}
			if proto.Unmarshal(raw, contact) == nil && contact.GetVcard() != "" {
				em.body = "[Kontak] " + contact.GetDisplayName() + "\n" + contact.GetVcard()
			}
		}
	}
	if em.msgType != "" {
		em.isForwarded, em.forwardingScore = forwardedOf(unwrapped)
	}
	return em
}
