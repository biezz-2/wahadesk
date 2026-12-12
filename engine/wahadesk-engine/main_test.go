package main

import (
	"encoding/base64"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"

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
