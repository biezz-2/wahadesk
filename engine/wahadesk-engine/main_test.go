package main

import (
	"encoding/base64"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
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
