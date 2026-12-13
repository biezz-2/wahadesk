package main

import (
	"context"
	"database/sql"
	"encoding/base64"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"go.mau.fi/whatsmeow/appstate"
	waCommon "go.mau.fi/whatsmeow/proto/waCommon"
	waE2E "go.mau.fi/whatsmeow/proto/waE2E"
	"go.mau.fi/whatsmeow/types"
	"google.golang.org/protobuf/proto"
	_ "modernc.org/sqlite"
)

func testEngine(t *testing.T) (*Engine, *SessionRunner, *[]*waE2E.Message) {
	t.Helper()
	db, err := sql.Open("sqlite", ":memory:")
	if err != nil {
		t.Fatal(err)
	}
	db.SetMaxOpenConns(1)
	if err := initCacheSchema(db); err != nil {
		t.Fatal(err)
	}
	sent := &[]*waE2E.Message{}
	eng := &Engine{
		cacheDB:   db,
		sessions:  map[string]*SessionRunner{},
		wsClients: map[*websocket.Conn]struct{}{},
	}
	sr := &SessionRunner{name: "default", status: "WORKING"}
	eng.sessions["default"] = sr
	seq := 0
	eng.msgOpsSend = func(ctx context.Context, r *SessionRunner, chat types.JID, msg *waE2E.Message) (string, int64, error) {
		*sent = append(*sent, msg)
		seq++
		return "AKSI-" + chat.User + "-" + string(rune('0'+seq)), time.Now().Unix(), nil
	}
	eng.msgOpsAppState = func(ctx context.Context, r *SessionRunner, patch appstate.PatchInfo) error {
		if patch.Type != appstate.WAPatchRegularHigh || len(patch.Mutations) != 1 ||
			patch.Mutations[0].Version != 3 ||
			patch.Mutations[0].Index[0] != appstate.IndexDeleteMessageForMe {
			t.Errorf("patch delete-for-me salah: %+v", patch)
		}
		return nil
	}
	return eng, sr, sent
}

func seedMsg(t *testing.T, e *Engine, id, chat, from string, fromMe bool, body, typ, protoB64 string, ts int64) {
	t.Helper()
	fromMeInt := 0
	if fromMe {
		fromMeInt = 1
	}
	_, err := e.cacheDB.Exec(`INSERT INTO messages (session_name,message_id,chat_id,from_jid,to_jid,from_me,body,msg_type,media_proto_b64,timestamp)
		VALUES ('default',?,?,?,?,?,?,?,?,?)`, id, chat, from, chat, fromMeInt, body, typ, protoB64, ts)
	if err != nil {
		t.Fatal(err)
	}
}

func reqJSON(method, target, body string) *http.Request {
	return httptest.NewRequest(method, target, strings.NewReader(body))
}

func TestEditAndRevokeOwnMessage(t *testing.T) {
	eng, sr, sent := testEngine(t)
	chat := "6281@s.whatsapp.net"
	seedMsg(t, eng, "M1", chat, chat, true, "halo", "text", "", time.Now().Unix())
	jid, _ := parseTargetJID(chat)

	rec := httptest.NewRecorder()
	eng.handleEditMessage(rec, reqJSON("PUT", "/", `{"text":"halo baru"}`), sr, jid, chat, "M1")
	if rec.Code != 200 {
		t.Fatalf("edit code=%d body=%s", rec.Code, rec.Body.String())
	}
	pm := (*sent)[0].GetEditedMessage().GetMessage().GetProtocolMessage()
	if pm.GetKey().GetID() != "M1" || pm.GetEditedMessage().GetConversation() != "halo baru" {
		t.Fatalf("proto edit salah: %+v", pm)
	}
	var body string
	var edited int
	_ = eng.cacheDB.QueryRow(`SELECT body,is_edited FROM messages WHERE message_id='M1'`).Scan(&body, &edited)
	if body != "halo baru" || edited != 1 {
		t.Fatalf("cache edit: %q %d", body, edited)
	}

	rec = httptest.NewRecorder()
	eng.handleRevokeMessage(rec, reqJSON("DELETE", "/", ""), sr, jid, chat, "M1")
	if rec.Code != 200 {
		t.Fatalf("revoke code=%d body=%s", rec.Code, rec.Body.String())
	}
	if (*sent)[1].GetProtocolMessage().GetType() != waE2E.ProtocolMessage_REVOKE {
		t.Fatal("proto revoke salah")
	}
	var revoked int
	_ = eng.cacheDB.QueryRow(`SELECT is_revoked FROM messages WHERE message_id='M1'`).Scan(&revoked)
	if revoked != 1 {
		t.Fatal("cache revoked tidak ditandai; baris harus dipertahankan")
	}
}

func TestEditRejectsOtherAndOld(t *testing.T) {
	eng, sr, _ := testEngine(t)
	chat := "6281@s.whatsapp.net"
	seedMsg(t, eng, "M2", chat, chat, false, "punya orang", "text", "", time.Now().Unix())
	seedMsg(t, eng, "M3", chat, chat, true, "lama", "text", "", time.Now().Unix()-3600)
	jid, _ := parseTargetJID(chat)
	for _, id := range []string{"M2", "M3"} {
		rec := httptest.NewRecorder()
		eng.handleEditMessage(rec, reqJSON("PUT", "/", `{"text":"x"}`), sr, jid, chat, id)
		if rec.Code == 200 {
			t.Fatalf("edit %s harus ditolak", id)
		}
	}
}

func TestDeleteForMePatch(t *testing.T) {
	eng, sr, _ := testEngine(t)
	chat := "6281@s.whatsapp.net"
	seedMsg(t, eng, "M1", chat, chat, false, "halo", "text", "", time.Now().Unix())
	jid, _ := parseTargetJID(chat)
	rec := httptest.NewRecorder()
	eng.handleDeleteForMe(rec, reqJSON("POST", "/", `{}`), sr, jid, chat, "M1")
	if rec.Code != 200 {
		t.Fatalf("delete-for-me code=%d body=%s", rec.Code, rec.Body.String())
	}
	var out map[string]any
	_ = json.Unmarshal(rec.Body.Bytes(), &out)
	if out["syncGuaranteed"] != false {
		t.Fatal("syncGuaranteed harus false (jujur)")
	}
}

func TestForwardTextAndMediaAndMissingProto(t *testing.T) {
	eng, sr, sent := testEngine(t)
	seedMsg(t, eng, "T1", "6281@s.whatsapp.net", "6281@s.whatsapp.net", false, "teruskan ini", "text", "", time.Now().Unix())
	rec := httptest.NewRecorder()
	eng.handleForwardMessage(rec, reqJSON("POST", "/", `{"chatId":"6282@s.whatsapp.net","sourceChatId":"6281@s.whatsapp.net","messageId":"T1"}`), sr)
	if rec.Code != 200 {
		t.Fatalf("forward teks code=%d body=%s", rec.Code, rec.Body.String())
	}
	ci := (*sent)[0].GetExtendedTextMessage().GetContextInfo()
	if !ci.GetIsForwarded() || ci.GetForwardingScore() < 1 {
		t.Fatal("forwarded context tidak ditandai")
	}

	img := &waE2E.ImageMessage{Caption: proto.String("foto"), Mimetype: proto.String("image/jpeg")}
	raw, _ := proto.Marshal(img)
	seedMsg(t, eng, "I1", "6281@s.whatsapp.net", "6281@s.whatsapp.net", false, "[Foto] foto", "image", base64.StdEncoding.EncodeToString(raw), time.Now().Unix())
	rec = httptest.NewRecorder()
	eng.handleForwardMessage(rec, reqJSON("POST", "/", `{"chatId":"6282@s.whatsapp.net","messageId":"I1"}`), sr)
	if rec.Code != 200 || (*sent)[1].GetImageMessage() == nil ||
		!(*sent)[1].GetImageMessage().GetContextInfo().GetIsForwarded() {
		t.Fatalf("forward media gagal code=%d body=%s", rec.Code, rec.Body.String())
	}

	seedMsg(t, eng, "I2", "6281@s.whatsapp.net", "6281@s.whatsapp.net", false, "[Foto]", "image", "", time.Now().Unix())
	rec = httptest.NewRecorder()
	eng.handleForwardMessage(rec, reqJSON("POST", "/", `{"chatId":"6282@s.whatsapp.net","messageId":"I2"}`), sr)
	if rec.Code != http.StatusConflict {
		t.Fatalf("media tanpa proto harus 409 jujur, dapat %d", rec.Code)
	}
}

func TestPinLimitAndDuration(t *testing.T) {
	eng, sr, sent := testEngine(t)
	chat := "120363000000000001@g.us"
	jid, _ := parseTargetJID(chat)
	for i := 0; i < 4; i++ {
		seedMsg(t, eng, "P"+string(rune('1'+i)), chat, "6281@s.whatsapp.net", false, "x", "text", "", time.Now().Unix())
	}
	for i := 0; i < 3; i++ {
		rec := httptest.NewRecorder()
		eng.handlePinMessage(rec, reqJSON("POST", "/", `{"duration":604800}`), sr, jid, chat, "P"+string(rune('1'+i)), true)
		if rec.Code != 200 {
			t.Fatalf("pin %d code=%d body=%s", i, rec.Code, rec.Body.String())
		}
	}
	if (*sent)[0].GetPinInChatMessage().GetKey().GetParticipant() != "6281@s.whatsapp.net" {
		t.Fatal("participant grup harus terisi sender non-AD")
	}
	rec := httptest.NewRecorder()
	eng.handlePinMessage(rec, reqJSON("POST", "/", `{"duration":604800}`), sr, jid, chat, "P4", true)
	if rec.Code != http.StatusConflict {
		t.Fatalf("pin ke-4 harus 409, dapat %d", rec.Code)
	}
	rec = httptest.NewRecorder()
	eng.handlePinMessage(rec, reqJSON("POST", "/", `{"duration":123}`), sr, jid, chat, "P4", true)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("durasi salah harus 400, dapat %d", rec.Code)
	}
}

func TestExtractPollLocationContactForwarded(t *testing.T) {
	poll := &waE2E.Message{PollCreationMessage: &waE2E.PollCreationMessage{
		Name: proto.String("Makan?"),
		Options: []*waE2E.PollCreationMessage_Option{
			{OptionName: proto.String("Nasi")}, {OptionName: proto.String("Mie")},
		},
		SelectableOptionsCount: proto.Uint32(1),
		ContextInfo:            &waE2E.ContextInfo{IsForwarded: proto.Bool(true), ForwardingScore: proto.Uint32(2)},
	}}
	em := extractMessageAndMedia(poll)
	if em.msgType != "poll" || !strings.Contains(em.body, "Makan?") || !em.isForwarded || em.forwardingScore != 2 || em.protoB64 == "" {
		t.Fatalf("ekstrak polling salah: %+v", em)
	}
	loc := &waE2E.Message{LocationMessage: &waE2E.LocationMessage{
		DegreesLatitude: proto.Float64(-6.2), DegreesLongitude: proto.Float64(106.8),
		Name: proto.String("Jakarta"),
	}}
	em = extractMessageAndMedia(loc)
	if em.msgType != "location" || !strings.Contains(em.body, "-6.200000") {
		t.Fatalf("ekstrak lokasi salah: %+v", em)
	}
	contact := &waE2E.Message{ContactMessage: &waE2E.ContactMessage{
		DisplayName: proto.String("Budi"), Vcard: proto.String(vcardFor("Budi", "6281234567890")),
	}}
	em = extractMessageAndMedia(contact)
	if em.msgType != "contact" || !strings.Contains(em.body, "BEGIN:VCARD") {
		t.Fatalf("ekstrak kontak salah: %+v", em)
	}
}

func TestSendPollLocationContact(t *testing.T) {
	eng, sr, sent := testEngine(t)
	rec := httptest.NewRecorder()
	eng.handleSendPoll(rec, reqJSON("POST", "/", `{"chatId":"6281@s.whatsapp.net","poll":{"name":"Pilih?","options":["A","B"],"multipleAnswers":true}}`), sr)
	if rec.Code != 200 || (*sent)[0].GetPollCreationMessage().GetSelectableOptionsCount() != 0 {
		t.Fatalf("sendPoll gagal code=%d body=%s", rec.Code, rec.Body.String())
	}
	rec = httptest.NewRecorder()
	eng.handleSendLocation(rec, reqJSON("POST", "/", `{"chatId":"6281@s.whatsapp.net","latitude":-6.2,"longitude":106.8,"title":"Jakarta"}`), sr)
	if rec.Code != 200 || (*sent)[1].GetLocationMessage() == nil {
		t.Fatalf("sendLocation gagal code=%d", rec.Code)
	}
	rec = httptest.NewRecorder()
	eng.handleSendContact(rec, reqJSON("POST", "/", `{"chatId":"6281@s.whatsapp.net","contacts":[{"fullName":"Budi","phoneNumber":"6281234567890"}]}`), sr)
	if rec.Code != 200 || !strings.Contains((*sent)[2].GetContactMessage().GetVcard(), "waid=6281234567890") {
		t.Fatalf("sendContact gagal code=%d body=%s", rec.Code, rec.Body.String())
	}
	// Proto tersimpan agar bisa diteruskan.
	var n int
	_ = eng.cacheDB.QueryRow(`SELECT COUNT(*) FROM messages WHERE media_proto_b64 != ''`).Scan(&n)
	if n != 3 {
		t.Fatalf("proto kiriman baru harus tersimpan, dapat %d", n)
	}
}

func TestProtocolEditRevokePinIncoming(t *testing.T) {
	eng, sr, _ := testEngine(t)
	chat := "6281@s.whatsapp.net"
	seedMsg(t, eng, "M1", chat, chat, false, "awal", "text", "", time.Now().Unix())
	edit := &waE2E.Message{EditedMessage: &waE2E.FutureProofMessage{Message: &waE2E.Message{
		ProtocolMessage: &waE2E.ProtocolMessage{
			Type:          waE2E.ProtocolMessage_MESSAGE_EDIT.Enum(),
			Key:           &waCommon.MessageKey{ID: proto.String("M1"), RemoteJID: proto.String(chat)},
			EditedMessage: &waE2E.Message{Conversation: proto.String("baru")},
		},
	}}}
	if !eng.protocolAction(sr, chat, "AKSI-E", edit, time.Now().Unix()) {
		t.Fatal("edit masuk harus ditangani sebagai aksi")
	}
	var body string
	var edited int
	_ = eng.cacheDB.QueryRow(`SELECT body,is_edited FROM messages WHERE message_id='M1'`).Scan(&body, &edited)
	if body != "baru" || edited != 1 {
		t.Fatalf("edit masuk tidak diterapkan: %q %d", body, edited)
	}
	pin := &waE2E.Message{
		PinInChatMessage: &waE2E.PinInChatMessage{
			Key:  &waCommon.MessageKey{ID: proto.String("M1"), RemoteJID: proto.String(chat)},
			Type: waE2E.PinInChatMessage_PIN_FOR_ALL.Enum(),
		},
		MessageContextInfo: &waE2E.MessageContextInfo{MessageAddOnDurationInSecs: proto.Uint32(86400)},
	}
	if !eng.protocolAction(sr, chat, "AKSI-P", pin, 1000) {
		t.Fatal("pin masuk harus ditangani")
	}
	var until int64
	_ = eng.cacheDB.QueryRow(`SELECT pinned_until FROM messages WHERE message_id='M1'`).Scan(&until)
	if until != 1000+86400 {
		t.Fatalf("pinned_until=%d", until)
	}
	revoke := &waE2E.Message{ProtocolMessage: &waE2E.ProtocolMessage{
		Type: waE2E.ProtocolMessage_REVOKE.Enum(),
		Key:  &waCommon.MessageKey{ID: proto.String("M1"), RemoteJID: proto.String(chat)},
	}}
	if !eng.protocolAction(sr, chat, "AKSI-R", revoke, time.Now().Unix()) {
		t.Fatal("revoke masuk harus ditangani")
	}
	var revoked int
	_ = eng.cacheDB.QueryRow(`SELECT is_revoked FROM messages WHERE message_id='M1'`).Scan(&revoked)
	if revoked != 1 {
		t.Fatal("revoke masuk tidak diterapkan")
	}
}
