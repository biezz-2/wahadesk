package main

import (
	"database/sql"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	waE2E "go.mau.fi/whatsmeow/proto/waE2E"
	"go.mau.fi/whatsmeow/types"
	"google.golang.org/protobuf/proto"
)

func TestViewOnceMessagesAreFiltered(t *testing.T) {
	viewOnceImg := &waE2E.Message{
		ImageMessage: &waE2E.ImageMessage{
			Caption:  proto.String("rahasia sekali lihat"),
			ViewOnce: proto.Bool(true),
		},
	}
	if !isViewOnceMessage(viewOnceImg) {
		t.Fatal("expected image with ViewOnce=true to be detected")
	}
	em := extractMessageAndMedia(viewOnceImg)
	if !em.isViewOnce || em.body != "" {
		t.Fatalf("expected view-once message to be dropped, got %+v", em)
	}

	wrapped := &waE2E.Message{
		ViewOnceMessageV2: &waE2E.FutureProofMessage{
			Message: &waE2E.Message{
				VideoMessage: &waE2E.VideoMessage{
					Caption: proto.String("video rahasia"),
				},
			},
		},
	}
	if !isViewOnceMessage(wrapped) {
		t.Fatal("expected ViewOnceMessageV2 envelope to be detected")
	}
	em2 := extractMessageAndMedia(wrapped)
	if !em2.isViewOnce || em2.body != "" {
		t.Fatalf("expected ViewOnceMessageV2 to be dropped, got %+v", em2)
	}
}

func TestEphemeralExpirationExtracted(t *testing.T) {
	msg := &waE2E.Message{
		EphemeralMessage: &waE2E.FutureProofMessage{
			Message: &waE2E.Message{
				ExtendedTextMessage: &waE2E.ExtendedTextMessage{
					Text: proto.String("pesan sementara 24 jam"),
					ContextInfo: &waE2E.ContextInfo{
						Expiration: proto.Uint32(86400),
					},
				},
			},
		},
	}
	if sec := extractEphemeralSeconds(msg); sec != 86400 {
		t.Fatalf("expected 86400s expiration, got %d", sec)
	}
	em := extractMessageAndMedia(msg)
	if em.body != "pesan sementara 24 jam" || em.ephemeralSecs != 86400 {
		t.Fatalf("unexpected extraction result: %+v", em)
	}
}

func TestCapabilitiesEndpointReturnsEmbeddedFlags(t *testing.T) {
	eng := &Engine{apiKey: "test-secret"}
	req := httptest.NewRequest(http.MethodGet, "/api/capabilities", nil)
	req.Header.Set("X-Api-Key", "test-secret")
	rec := httptest.NewRecorder()

	eng.withAuth(eng.handleCapabilities)(rec, req)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200 OK, got %d", rec.Code)
	}
	var caps map[string]bool
	if err := json.Unmarshal(rec.Body.Bytes(), &caps); err != nil {
		t.Fatalf("invalid json: %v", err)
	}
	if !caps["appstate_sync"] || !caps["group_info"] || !caps["communities"] || !caps["status_post"] || !caps["receipts_ack"] {
		t.Fatalf("missing expected embedded capabilities: %+v", caps)
	}
	if caps["remote_waha"] {
		t.Fatalf("embedded engine must not report remote_waha=true")
	}
}

func testEngineWithCache(t *testing.T) *Engine {
	t.Helper()
	db, err := sql.Open("sqlite", filepath.Join(t.TempDir(), "cache.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { db.Close() })
	if err := initCacheSchema(db); err != nil {
		t.Fatal(err)
	}
	return &Engine{
		cacheDB:  db,
		sessions: map[string]*SessionRunner{"default": {name: "default"}},
	}
}

func overviewIDs(t *testing.T, eng *Engine, query string) ([]string, int) {
	t.Helper()
	req := httptest.NewRequest(http.MethodGet, "/api/default/chats/overview?"+query, nil)
	rec := httptest.NewRecorder()
	eng.handleSessionScopedRoutes(rec, req)
	if rec.Code != http.StatusOK {
		return nil, rec.Code
	}
	var out []map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
		t.Fatal(err)
	}
	ids := make([]string, 0, len(out))
	for _, row := range out {
		ids = append(ids, row["id"].(string))
	}
	return ids, rec.Code
}

// Issue 3: arsip/channel lama tidak terdorong jendela 200 teratas
// karena overview berfilter memuat subset-nya sendiri.
func TestOverviewFilterArchivedAndChannel(t *testing.T) {
	eng := testEngineWithCache(t)
	for i := 0; i < 210; i++ {
		_, err := eng.cacheDB.Exec(
			`INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body)
			 VALUES ('default', ?, ?, 0, ?, '')`,
			fmt.Sprintf("6280000000%03d@s.whatsapp.net", i), fmt.Sprintf("Kontak %d", i), 10000+i)
		if err != nil {
			t.Fatal(err)
		}
	}
	_, _ = eng.cacheDB.Exec(
		`INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body, is_archived, muted_until)
		 VALUES ('default', '6280000000999@s.whatsapp.net', 'Arsip Lama', 0, 1, '', 1, -1)`)
	_, _ = eng.cacheDB.Exec(
		`INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body, is_channel)
		 VALUES ('default', '120363000000000001@newsletter', 'Channel Sepi', 0, 0, '', 1)`)

	top, code := overviewIDs(t, eng, "limit=200&offset=0")
	if code != http.StatusOK || len(top) != 200 {
		t.Fatalf("overview utama: code=%d len=%d", code, len(top))
	}
	archived, code := overviewIDs(t, eng, "filter=archived&limit=200&offset=0")
	if code != http.StatusOK || len(archived) != 1 || archived[0] != "6280000000999@s.whatsapp.net" {
		t.Fatalf("filter archived: code=%d ids=%v", code, archived)
	}
	channels, code := overviewIDs(t, eng, "filter=channel&limit=200&offset=0")
	if code != http.StatusOK || len(channels) != 1 || channels[0] != "120363000000000001@newsletter" {
		t.Fatalf("filter channel: code=%d ids=%v", code, channels)
	}
	if _, code := overviewIDs(t, eng, "filter=ngawur"); code != http.StatusBadRequest {
		t.Fatalf("filter tidak dikenal harus 400, dapat %d", code)
	}
	// Paginasi stabil: halaman kedua tidak mengulang halaman pertama.
	page2, _ := overviewIDs(t, eng, "limit=200&offset=200")
	seen := map[string]bool{}
	for _, id := range top {
		seen[id] = true
	}
	for _, id := range page2 {
		if seen[id] {
			t.Fatalf("paginasi mengulang %s", id)
		}
	}
	if len(page2) != 12 {
		t.Fatalf("halaman kedua harus 12 baris, dapat %d", len(page2))
	}
}

// Issue 3: status >24 jam tidak tampil; yang masih berlaku tampil.
func TestStatusesFilteredTo24Hours(t *testing.T) {
	eng := testEngineWithCache(t)
	now := time.Now().Unix()
	for _, row := range []struct {
		id string
		ts int64
	}{
		{"baru", now - 3600},
		{"tepat-24jam", now - 24*3600 + 60},
		{"lama", now - 25*3600},
	} {
		_, err := eng.cacheDB.Exec(
			`INSERT INTO messages (session_name, message_id, chat_id, from_jid, to_jid, from_me, body, msg_type, timestamp)
			 VALUES ('default', ?, 'status@broadcast', '6280000000001@s.whatsapp.net', 'status@broadcast', 0, 'isi', 'text', ?)`,
			row.id, row.ts)
		if err != nil {
			t.Fatal(err)
		}
	}
	req := httptest.NewRequest(http.MethodGet, "/api/default/statuses?limit=100&offset=0", nil)
	rec := httptest.NewRecorder()
	eng.handleSessionScopedRoutes(rec, req)
	if rec.Code != http.StatusOK {
		t.Fatalf("statuses code=%d body=%s", rec.Code, rec.Body.String())
	}
	var out []map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
		t.Fatal(err)
	}
	if len(out) != 2 {
		t.Fatalf("harus 2 status <24 jam, dapat %d: %v", len(out), out)
	}
}

func TestMuteConversions(t *testing.T) {
	if got := mutedUntilFromMuteAction(false, 123); got != 0 {
		t.Fatalf("unmute = %d", got)
	}
	if got := mutedUntilFromMuteAction(true, -1); got != -1 {
		t.Fatalf("mute selamanya = %d", got)
	}
	if got := mutedUntilFromMuteAction(true, 1700000000000); got != 1700000000 {
		t.Fatalf("mute ms->detik = %d", got)
	}
	if got := normalizeHistoryMuteEndTime(0); got != 0 {
		t.Fatalf("history 0 = %d", got)
	}
	if got := normalizeHistoryMuteEndTime(1700000000); got != 1700000000 {
		t.Fatalf("history detik = %d", got)
	}
	if got := normalizeHistoryMuteEndTime(1700000000000); got != 1700000000 {
		t.Fatalf("history ms = %d", got)
	}
	if got := normalizeHistoryMuteEndTime(^uint64(0)); got != -1 {
		t.Fatalf("history sentinel = %d", got)
	}
}

func TestReplyContextInfoParticipantAndRemoteJID(t *testing.T) {
	group, _ := types.ParseJID("120363000000000000@g.us")
	ci := buildReplyContextInfo(replyQuoteRequest{
		ID: "STANZA1", Sender: "123456789012345@lid", SenderName: "Nama",
		Body: "halo", Type: "text",
	}, nil, group, "628999@s.whatsapp.net")
	if ci.GetStanzaID() != "STANZA1" || ci.GetParticipant() != "123456789012345@lid" {
		t.Fatalf("participant salah: %q %q", ci.GetStanzaID(), ci.GetParticipant())
	}
	if ci.GetRemoteJID() != "120363000000000000@g.us" {
		t.Fatalf("remoteJID salah: %q", ci.GetRemoteJID())
	}
	if ci.GetQuotedMessage().GetConversation() != "halo" {
		t.Fatalf("quoted teks salah")
	}
	cached := &cachedQuotedMessage{msgType: "text", body: "halo", fromJID: "6281234567890:3@s.whatsapp.net"}
	ci = buildReplyContextInfo(replyQuoteRequest{
		ID: "S2", Sender: "Nama Tampilan", Body: "halo", Type: "text",
	}, cached, group, "628999@s.whatsapp.net")
	if ci.GetParticipant() != "6281234567890@s.whatsapp.net" {
		t.Fatalf("participant cache salah: %q", ci.GetParticipant())
	}
	cached.fromMe = true
	ci = buildReplyContextInfo(replyQuoteRequest{ID: "S3", Body: "x", Type: "text"},
		cached, group, "628999@s.whatsapp.net")
	if ci.GetParticipant() != "628999@s.whatsapp.net" {
		t.Fatalf("participant sendiri salah: %q", ci.GetParticipant())
	}
	dm, _ := types.ParseJID("6281234567890@s.whatsapp.net")
	ci = buildReplyContextInfo(replyQuoteRequest{ID: "S4", Body: "x", Type: "text"},
		nil, dm, "628999@s.whatsapp.net")
	if ci.GetParticipant() != "6281234567890@s.whatsapp.net" {
		t.Fatalf("participant DM salah: %q", ci.GetParticipant())
	}
	// Grup tanpa identitas apa pun: participant kosong, bukan nama.
	ci = buildReplyContextInfo(replyQuoteRequest{
		ID: "S5", Sender: "Nama Tampilan", Body: "x", Type: "text",
	}, nil, group, "628999@s.whatsapp.net")
	if ci.GetParticipant() != "" {
		t.Fatalf("participant harus kosong: %q", ci.GetParticipant())
	}
}

func TestBuildQuotedMessagePerType(t *testing.T) {
	img := buildQuotedMessage(replyQuoteRequest{Type: "image", Body: "[Foto] liburan"}, nil)
	if img.GetImageMessage() == nil || img.GetImageMessage().GetCaption() != "liburan" {
		t.Fatalf("quoted image salah: %+v", img)
	}
	vid := buildQuotedMessage(replyQuoteRequest{Type: "video", Caption: "klip", DurationS: 9}, nil)
	if vid.GetVideoMessage() == nil || vid.GetVideoMessage().GetCaption() != "klip" ||
		vid.GetVideoMessage().GetSeconds() != 9 {
		t.Fatalf("quoted video salah")
	}
	stk := buildQuotedMessage(replyQuoteRequest{Type: "sticker", Body: "[Stiker]"}, nil)
	if stk.GetStickerMessage() == nil {
		t.Fatalf("quoted stiker salah")
	}
	doc := buildQuotedMessage(replyQuoteRequest{
		Type: "document", FileName: "laporan.pdf", MimeType: "application/pdf",
	}, nil)
	if doc.GetDocumentMessage() == nil ||
		doc.GetDocumentMessage().GetFileName() != "laporan.pdf" {
		t.Fatalf("quoted dokumen salah")
	}
	aud := buildQuotedMessage(replyQuoteRequest{Type: "audio", Body: "[Voice Note]", DurationS: 4}, nil)
	if aud.GetAudioMessage() == nil || !aud.GetAudioMessage().GetPTT() {
		t.Fatalf("quoted audio salah")
	}
	loc := buildQuotedMessage(replyQuoteRequest{Type: "location", Caption: "Kantor"}, nil)
	if loc.GetLocationMessage() == nil || loc.GetLocationMessage().GetName() != "Kantor" {
		t.Fatalf("quoted lokasi salah")
	}
	orig := &waE2E.ImageMessage{
		Caption:       proto.String("asli"),
		JPEGThumbnail: []byte{1, 2, 3},
		ContextInfo:   &waE2E.ContextInfo{StanzaID: proto.String("LAMA")},
	}
	raw, _ := proto.Marshal(orig)
	cached := &cachedQuotedMessage{
		msgType: "image", protoB64: base64.StdEncoding.EncodeToString(raw),
	}
	qm := buildQuotedMessage(replyQuoteRequest{Type: "image", Body: "[Foto] lain"}, cached)
	if qm.GetImageMessage().GetCaption() != "asli" ||
		len(qm.GetImageMessage().GetJPEGThumbnail()) != 3 ||
		qm.GetImageMessage().GetContextInfo() != nil {
		t.Fatalf("quoted proto cache salah")
	}
}

func TestExtractQuoteFromMediaBranches(t *testing.T) {
	ci := &waE2E.ContextInfo{
		StanzaID:    proto.String("Q1"),
		Participant: proto.String("123456789012345@lid"),
		QuotedMessage: &waE2E.Message{
			StickerMessage: &waE2E.StickerMessage{Mimetype: proto.String("image/webp")},
		},
	}
	for name, msg := range map[string]*waE2E.Message{
		"sticker":  {StickerMessage: &waE2E.StickerMessage{ContextInfo: ci}},
		"video":    {VideoMessage: &waE2E.VideoMessage{ContextInfo: ci}},
		"document": {DocumentMessage: &waE2E.DocumentMessage{ContextInfo: ci}},
		"audio":    {AudioMessage: &waE2E.AudioMessage{ContextInfo: ci}},
		"location": {LocationMessage: &waE2E.LocationMessage{
			Name: proto.String("Kantor"), ContextInfo: ci}},
	} {
		em := extractMessageAndMedia(msg)
		if em.quotedID != "Q1" || em.quotedSender != "123456789012345@lid" ||
			em.quotedBody != "[Stiker]" {
			t.Fatalf("%s: quote hilang: %+v", name, em)
		}
		if name == "location" && em.body != "[Lokasi] Kantor" {
			t.Fatalf("body lokasi salah: %q", em.body)
		}
	}
}

func TestExtractImageAndVideoThumbnails(t *testing.T) {
	thumb := []byte{0xff, 0xd8, 0xff, 0x01}
	img := extractMessageAndMedia(&waE2E.Message{
		ImageMessage: &waE2E.ImageMessage{
			Caption:       proto.String("catatan"),
			Mimetype:      proto.String("image/jpeg"),
			JPEGThumbnail: thumb,
		},
	})
	if img.msgType != "image" || img.body != "catatan" {
		t.Fatalf("unexpected image extraction: %+v", img)
	}
	if img.thumbB64 != base64.StdEncoding.EncodeToString(thumb) {
		t.Fatalf("image JPEGThumbnail not preserved: %q", img.thumbB64)
	}

	vid := extractMessageAndMedia(&waE2E.Message{
		VideoMessage: &waE2E.VideoMessage{
			Caption:       proto.String("demo"),
			Mimetype:      proto.String("video/mp4"),
			Seconds:       proto.Uint32(65),
			JPEGThumbnail: thumb,
		},
	})
	if vid.msgType != "video" || vid.durationS != 65 || vid.thumbB64 == "" {
		t.Fatalf("video thumbnail/duration missing: %+v", vid)
	}

	gif := extractMessageAndMedia(&waE2E.Message{
		VideoMessage: &waE2E.VideoMessage{
			Mimetype:      proto.String("video/mp4"),
			GifPlayback:   proto.Bool(true),
			JPEGThumbnail: thumb,
		},
	})
	if gif.msgType != "gif" || gif.thumbB64 == "" {
		t.Fatalf("gif classification/thumbnail missing: %+v", gif)
	}
}

func TestExtForMimeMediaContainers(t *testing.T) {
	cases := map[string]string{
		"image/gif":       ".gif",
		"video/webm":      ".webm",
		"video/quicktime": ".mov",
		"video/3gpp":      ".3gp",
		"image/heic":      ".heic",
		"audio/aac":       ".m4a",
	}
	for mime, want := range cases {
		if got := extForMime(mime, ""); got != want {
			t.Fatalf("extForMime(%q) = %q, want %q", mime, got, want)
		}
	}
}

func TestMediaDownloadErrorMessageExpired(t *testing.T) {
	msg := mediaDownloadErrorMessage(errors.New("download failed: 404 not found"))
	if !strings.Contains(msg, "kedaluwarsa") {
		t.Fatalf("expected expired explanation, got %q", msg)
	}
	if got := mediaDownloadErrorMessage(errors.New("boom")); got != "boom" {
		t.Fatalf("unexpected passthrough: %q", got)
	}
}

func TestWriteThumbJPEGAndCacheFile(t *testing.T) {
	rec := httptest.NewRecorder()
	if !writeThumbJPEG(rec, base64.StdEncoding.EncodeToString([]byte("jpeg"))) {
		t.Fatal("expected thumbnail written")
	}
	if rec.Header().Get("X-Media-Thumb") != "1" || rec.Body.String() != "jpeg" {
		t.Fatalf("unexpected thumbnail response: %v %q", rec.Header(), rec.Body.String())
	}
	if writeThumbJPEG(httptest.NewRecorder(), "") {
		t.Fatal("empty thumbnail must not be written")
	}

	dir := t.TempDir()
	path := filepath.Join(dir, "media.mp4")
	if err := os.WriteFile(path, []byte("trunc"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := writeMediaCacheFile(path, []byte("full-data")); err != nil {
		t.Fatal(err)
	}
	data, err := os.ReadFile(path)
	if err != nil || string(data) != "full-data" {
		t.Fatalf("truncated cache not replaced: %q %v", data, err)
	}
}

func TestValidateVoiceMeta(t *testing.T) {
	wf := base64.StdEncoding.EncodeToString([]byte{0, 50, 100})
	secs, wave, err := validateVoiceMeta("voice", 7, wf)
	if err != nil || secs != 7 || len(wave) != 3 || wave[2] != 100 {
		t.Fatalf("voice meta valid ditolak: secs=%d wave=%v err=%v", secs, wave, err)
	}
	if secs, wave, err := validateVoiceMeta("image", 7, wf); err != nil || secs != 0 || wave != nil {
		t.Fatalf("kind non-voice harus mengabaikan metadata: %d %v %v", secs, wave, err)
	}
	for _, tc := range []struct {
		dur int64
		wf  string
	}{
		{-1, wf},
		{961, wf},
		{7, "bukan-base64!"},
		{7, base64.StdEncoding.EncodeToString([]byte{101})},
		{7, base64.StdEncoding.EncodeToString(make([]byte, 513))},
	} {
		if _, _, err := validateVoiceMeta("voice", tc.dur, tc.wf); err == nil {
			t.Fatalf("voice meta tidak valid diterima: dur=%d wf=%q", tc.dur, tc.wf)
		}
	}
}
