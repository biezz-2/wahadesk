package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"

	waE2E "go.mau.fi/whatsmeow/proto/waE2E"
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
