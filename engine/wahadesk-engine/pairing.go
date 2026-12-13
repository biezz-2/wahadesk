package main

// Pairing code (kode tautan 8 karakter) sebagai alternatif QR.
//
// Sumber API:
//   - whatsmeow: Client.PairPhone(ctx, phone, showPushNotification,
//     clientType, clientDisplayName) — klien harus sudah Connect dan
//     event QR pertama sudah diterima; jendela login QR ~160 detik
//     sejak connect, jadi kode diminta sesegera mungkin.
//     https://github.com/tulir/whatsmeow/blob/main/pair-code.go
//   - WAHA resmi: POST /api/{session}/auth/request-code
//     body {"phoneNumber":"12132132130"} -> {"code":"ABCD-ABCD"}.
//     https://waha.devlike.pro/docs/how-to/sessions/#get-pairing-code
// Endpoint engine ini sengaja memakai bentuk WAHA yang sama agar
// waha-client satu jalur untuk embedded maupun WAHA Remote.

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"strings"
	"time"

	"go.mau.fi/whatsmeow"
)

// Jendela login QR whatsmeow: websocket login ditutup setelah kode QR
// habis (~160 detik). Kedaluwarsa persis kode pairing tidak
// didokumentasikan WhatsApp; angka ini batas atas jujur dari QR
// pertama, bukan janji kode berlaku selama itu.
const pairingWindowSeconds = 160

// normalizePairingPhone memvalidasi nomor format internasional
// (kode negara + nomor, tanpa awalan 0). Mengembalikan digit saja.
func normalizePairingPhone(raw string) (string, error) {
	raw = strings.TrimSpace(raw)
	var digits strings.Builder
	for i, r := range raw {
		switch {
		case r >= '0' && r <= '9':
			digits.WriteRune(r)
		case r == '+' && i == 0:
		case r == ' ' || r == '-' || r == '(' || r == ')' || r == '.':
		default:
			return "", fmt.Errorf("nomor mengandung karakter tidak valid")
		}
	}
	phone := digits.String()
	if strings.HasPrefix(phone, "0") {
		return "", fmt.Errorf("nomor harus format internasional dengan kode negara, tanpa awalan 0 (contoh +62...)")
	}
	if len(phone) < 7 || len(phone) > 15 {
		return "", fmt.Errorf("panjang nomor internasional harus 7-15 digit termasuk kode negara")
	}
	return phone, nil
}

// formatPairingCode mengelompokkan kode 8 karakter menjadi XXXX-XXXX.
func formatPairingCode(code string) string {
	clean := strings.ToUpper(strings.ReplaceAll(strings.TrimSpace(code), "-", ""))
	if len(clean) == 8 {
		return clean[:4] + "-" + clean[4:]
	}
	return clean
}

func (e *Engine) pairingExpiresInSeconds(sr *SessionRunner) int {
	sr.mu.RLock()
	first := sr.qrFirstAt
	sr.mu.RUnlock()
	if first.IsZero() {
		return 0
	}
	remaining := pairingWindowSeconds - int(time.Since(first).Seconds())
	if remaining < 0 {
		return 0
	}
	return remaining
}

// handleRequestPairingCode: POST /api/{session}/auth/request-code
// Tidak pernah me-log nomor/kode; sesi yang sudah tertaut ditolak
// (tidak ada pairing ulang/logout diam-diam).
func (e *Engine) handleRequestPairingCode(w http.ResponseWriter, r *http.Request, sr *SessionRunner) {
	if r.Method != http.MethodPost {
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return
	}
	var req struct {
		PhoneNumber string `json:"phoneNumber"`
		Phone       string `json:"phone"`
	}
	body, err := io.ReadAll(io.LimitReader(r.Body, 4096))
	if err != nil || json.Unmarshal(body, &req) != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "body JSON tidak valid; kirim {\"phoneNumber\":\"+62...\"}"})
		return
	}
	rawPhone := req.PhoneNumber
	if rawPhone == "" {
		rawPhone = req.Phone
	}
	phone, err := normalizePairingPhone(rawPhone)
	if err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": err.Error()})
		return
	}

	sr.mu.RLock()
	status, latestQR := sr.status, sr.latestQR
	sr.mu.RUnlock()
	if status == "WORKING" {
		writeJSON(w, http.StatusConflict, map[string]string{"error": "sesi sudah tertaut; kode pairing tidak diperlukan dan sesi tidak akan dipairing ulang"})
		return
	}
	// whatsmeow: PairPhone hanya sah setelah Connect + event QR
	// pertama. Tanpa QR aktif, jujur 409 agar UI menyuruh menunggu/
	// menyegarkan, bukan menggantung.
	if latestQR == "" || status != "SCAN_QR_CODE" {
		writeJSON(w, http.StatusConflict, map[string]string{"error": "sesi belum siap untuk kode pairing; tunggu kode QR tampil lalu coba lagi"})
		return
	}

	ctx, cancel := context.WithTimeout(r.Context(), 25*time.Second)
	defer cancel()
	var code string
	if e.pairPhone != nil {
		code, err = e.pairPhone(ctx, sr, phone)
	} else {
		if sr.client == nil || sr.client.Store == nil || sr.client.Store.ID != nil {
			writeJSON(w, http.StatusConflict, map[string]string{"error": "sesi sudah tertaut atau belum terhubung; kode pairing tidak diminta"})
			return
		}
		if !sr.client.IsConnected() {
			writeJSON(w, http.StatusConflict, map[string]string{"error": "engine belum terhubung ke WhatsApp; tunggu QR tampil lalu coba lagi"})
			return
		}
		code, err = sr.client.PairPhone(ctx, phone, true, whatsmeow.PairClientChrome, "Chrome (Windows)")
	}
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": "WhatsApp menolak permintaan kode pairing: " + err.Error()})
		return
	}
	formatted := formatPairingCode(code)
	if len(strings.ReplaceAll(formatted, "-", "")) != 8 {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": "respons kode pairing dari WhatsApp tidak berbentuk 8 karakter"})
		return
	}
	expires := e.pairingExpiresInSeconds(sr)
	// Event status tanpa kode/nomor (kode hanya di respons HTTP ini).
	e.broadcast(wsEnvelope{
		ID:      fmt.Sprintf("pairing-%s-%d", sr.name, time.Now().UnixNano()),
		Event:   "session.pairing_code",
		Session: sr.name,
		Payload: map[string]any{"status": "SCAN_QR_CODE", "expiresInSeconds": expires},
	})
	writeJSON(w, http.StatusCreated, map[string]any{
		"code":             formatted,
		"expiresInSeconds": expires,
	})
}
