package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

func pairingEngine(fake func(ctx context.Context, r *SessionRunner, phone string) (string, error)) *Engine {
	return &Engine{
		sessions: map[string]*SessionRunner{
			"default": {name: "default", status: "SCAN_QR_CODE", latestQR: "qr-fixture", qrFirstAt: time.Now()},
		},
		pairPhone: fake,
	}
}

func postPairing(t *testing.T, eng *Engine, body string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodPost, "/api/default/auth/request-code", strings.NewReader(body))
	rec := httptest.NewRecorder()
	eng.handleSessionScopedRoutes(rec, req)
	return rec
}

func TestNormalizePairingPhone(t *testing.T) {
	ok, err := normalizePairingPhone("+62 812-3456-7890")
	if err != nil || ok != "6281234567890" {
		t.Fatalf("internasional: %q %v", ok, err)
	}
	for _, bad := range []string{"081234567890", "123", "+62abc", "", "+1234567890123456"} {
		if _, err := normalizePairingPhone(bad); err == nil {
			t.Fatalf("harus ditolak: %q", bad)
		}
	}
	if got := formatPairingCode("abcd1234"); got != "ABCD-1234" {
		t.Fatalf("format: %s", got)
	}
}

func TestRequestPairingCodeMockSuccess(t *testing.T) {
	var gotPhone string
	eng := pairingEngine(func(ctx context.Context, r *SessionRunner, phone string) (string, error) {
		gotPhone = phone
		return "WXYZ5678", nil
	})
	eng.wsClients = nil
	rec := postPairing(t, eng, `{"phoneNumber":"+62 812-3456-7890"}`)
	if rec.Code != http.StatusCreated {
		t.Fatalf("code=%d body=%s", rec.Code, rec.Body.String())
	}
	var out map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
		t.Fatal(err)
	}
	if out["code"] != "WXYZ-5678" || gotPhone != "6281234567890" {
		t.Fatalf("out=%v phone=%s", out, gotPhone)
	}
	if exp, _ := out["expiresInSeconds"].(float64); exp <= 0 || exp > pairingWindowSeconds {
		t.Fatalf("expiresInSeconds=%v", out["expiresInSeconds"])
	}
}

func TestRequestPairingCodeHonestErrors(t *testing.T) {
	// Nomor lokal 0... -> 400, fake tidak dipanggil.
	called := false
	eng := pairingEngine(func(ctx context.Context, r *SessionRunner, phone string) (string, error) {
		called = true
		return "ABCD1234", nil
	})
	if rec := postPairing(t, eng, `{"phoneNumber":"081234567890"}`); rec.Code != http.StatusBadRequest || called {
		t.Fatalf("nomor lokal: code=%d called=%v", rec.Code, called)
	}
	// Sudah tertaut -> 409, tidak pairing ulang.
	eng.sessions["default"].status = "WORKING"
	if rec := postPairing(t, eng, `{"phoneNumber":"+6281234567890"}`); rec.Code != http.StatusConflict || called {
		t.Fatalf("sudah tertaut: code=%d called=%v", rec.Code, called)
	}
	// Belum ada QR aktif -> 409.
	eng.sessions["default"].status = "STARTING"
	eng.sessions["default"].latestQR = ""
	if rec := postPairing(t, eng, `{"phoneNumber":"+6281234567890"}`); rec.Code != http.StatusConflict || called {
		t.Fatalf("belum siap: code=%d called=%v", rec.Code, called)
	}
	// Upstream menolak -> 502 jujur.
	eng.sessions["default"].status = "SCAN_QR_CODE"
	eng.sessions["default"].latestQR = "qr"
	eng.pairPhone = func(ctx context.Context, r *SessionRunner, phone string) (string, error) {
		return "", errors.New("not-authorized fixture")
	}
	rec := postPairing(t, eng, `{"phoneNumber":"+6281234567890"}`)
	if rec.Code != http.StatusBadGateway || !strings.Contains(rec.Body.String(), "not-authorized fixture") {
		t.Fatalf("upstream: code=%d body=%s", rec.Code, rec.Body.String())
	}
	// GET -> 405.
	req := httptest.NewRequest(http.MethodGet, "/api/default/auth/request-code", nil)
	rec2 := httptest.NewRecorder()
	eng.handleSessionScopedRoutes(rec2, req)
	if rec2.Code != http.StatusMethodNotAllowed {
		t.Fatalf("GET harus 405, dapat %d", rec2.Code)
	}
}

// Fixture sintetis >200 chat: halaman 2 + header total/has-more.
func TestOverviewPaginationBeyond200(t *testing.T) {
	eng := testEngineWithCache(t)
	for i := 0; i < 250; i++ {
		_, err := eng.cacheDB.Exec(
			`INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body)
			 VALUES ('default', ?, ?, 0, ?, '')`,
			fmt.Sprintf("6281000000%03d@s.whatsapp.net", i), fmt.Sprintf("Sintetis %d", i), 20000+i)
		if err != nil {
			t.Fatal(err)
		}
	}
	req := httptest.NewRequest(http.MethodGet, "/api/default/chats/overview?limit=200&offset=200", nil)
	rec := httptest.NewRecorder()
	eng.handleSessionScopedRoutes(rec, req)
	if rec.Code != http.StatusOK {
		t.Fatalf("code=%d body=%s", rec.Code, rec.Body.String())
	}
	if rec.Header().Get("X-Total-Count") != "250" || rec.Header().Get("X-Has-More") != "false" {
		t.Fatalf("headers total=%s hasMore=%s", rec.Header().Get("X-Total-Count"), rec.Header().Get("X-Has-More"))
	}
	var out []map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil || len(out) != 50 {
		t.Fatalf("halaman2 len=%d err=%v", len(out), err)
	}
	req = httptest.NewRequest(http.MethodGet, "/api/default/chats/overview?limit=200&offset=0", nil)
	rec = httptest.NewRecorder()
	eng.handleSessionScopedRoutes(rec, req)
	if rec.Header().Get("X-Has-More") != "true" {
		t.Fatalf("halaman1 hasMore=%s", rec.Header().Get("X-Has-More"))
	}
}

// Fixture sintetis >50 pesan: cursor before_ts/before_id memuat yang
// lebih lama tanpa duplikat, header total/has-more jujur.
func TestMessagesCursorPaginationBeyond50(t *testing.T) {
	eng := testEngineWithCache(t)
	chat := "6281000000001@s.whatsapp.net"
	for i := 0; i < 120; i++ {
		_, err := eng.cacheDB.Exec(
			`INSERT INTO messages (session_name, message_id, chat_id, from_jid, to_jid, from_me, body, msg_type, timestamp)
			 VALUES ('default', ?, ?, ?, ?, 0, ?, 'text', ?)`,
			fmt.Sprintf("msg-%03d", i), chat, chat, chat, fmt.Sprintf("sintetis %d", i), 30000+i)
		if err != nil {
			t.Fatal(err)
		}
	}
	get := func(query string) ([]map[string]any, *httptest.ResponseRecorder) {
		req := httptest.NewRequest(http.MethodGet, "/api/default/chats/"+chat+"/messages?"+query, nil)
		rec := httptest.NewRecorder()
		eng.handleSessionScopedRoutes(rec, req)
		if rec.Code != http.StatusOK {
			t.Fatalf("code=%d body=%s", rec.Code, rec.Body.String())
		}
		var out []map[string]any
		if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
			t.Fatal(err)
		}
		return out, rec
	}
	page1, rec := get("limit=50")
	if len(page1) != 50 || rec.Header().Get("X-Total-Count") != "120" || rec.Header().Get("X-Has-More") != "true" {
		t.Fatalf("page1 len=%d total=%s hasMore=%s", len(page1), rec.Header().Get("X-Total-Count"), rec.Header().Get("X-Has-More"))
	}
	oldest := page1[len(page1)-1]
	page2, rec := get(fmt.Sprintf("limit=50&before_ts=%v&before_id=%v", oldest["timestamp"], oldest["id"]))
	if len(page2) != 50 || rec.Header().Get("X-Has-More") != "true" {
		t.Fatalf("page2 len=%d hasMore=%s", len(page2), rec.Header().Get("X-Has-More"))
	}
	seen := map[string]bool{}
	for _, m := range append(page1, page2...) {
		id := m["id"].(string)
		if seen[id] {
			t.Fatalf("duplikat cursor: %s", id)
		}
		seen[id] = true
	}
	oldest2 := page2[len(page2)-1]
	page3, rec := get(fmt.Sprintf("limit=50&before_ts=%v&before_id=%v", oldest2["timestamp"], oldest2["id"]))
	if len(page3) != 20 || rec.Header().Get("X-Has-More") != "false" {
		t.Fatalf("page3 len=%d hasMore=%s", len(page3), rec.Header().Get("X-Has-More"))
	}
	// Offset (jalur WAHA Remote) juga bekerja di engine.
	off, _ := get("limit=50&offset=100")
	if len(off) != 20 {
		t.Fatalf("offset len=%d", len(off))
	}
}
