package main

import (
	"context"
	"crypto/subtle"
	"database/sql"
	"encoding/json"
	"flag"
	"fmt"
	"log"
	"net"
	"net/http"
	"os"
	"os/signal"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"

	"github.com/gorilla/websocket"
	"go.mau.fi/whatsmeow"
	waE2E "go.mau.fi/whatsmeow/proto/waE2E"
	"go.mau.fi/whatsmeow/store/sqlstore"
	"go.mau.fi/whatsmeow/types"
	"go.mau.fi/whatsmeow/types/events"
	"google.golang.org/protobuf/proto"
	_ "modernc.org/sqlite"
)

type Engine struct {
	mu       sync.RWMutex
	apiKey   string
	dataDir  string
	status   string
	latestQR string
	client   *whatsmeow.Client
	cacheDB  *sql.DB

	wsMu      sync.Mutex
	wsClients map[*websocket.Conn]struct{}
}

type wsEnvelope struct {
	ID      string `json:"id,omitempty"`
	Event   string `json:"event"`
	Session string `json:"session"`
	Payload any    `json:"payload"`
}

func main() {
	listenAddr := flag.String("listen", "127.0.0.1:38421", "Loopback listen address")
	dataDir := flag.String("data-dir", "./wahadesk-engine-data", "Directory for local session and cache SQLite files")
	apiKeyFlag := flag.String("api-key", "", "Mandatory API key (or set WAHADESK_ENGINE_KEY)")
	flag.Parse()

	host, _, err := net.SplitHostPort(*listenAddr)
	if err != nil {
		log.Fatalf("invalid --listen address: %v", err)
	}
	ip := net.ParseIP(host)
	if ip == nil || !ip.IsLoopback() {
		log.Fatalf("refusing non-loopback bind address %q (FR-002)", host)
	}

	apiKey := *apiKeyFlag
	if apiKey == "" {
		apiKey = os.Getenv("WAHADESK_ENGINE_KEY")
	}
	if strings.TrimSpace(apiKey) == "" {
		log.Fatal("API key is required (--api-key or WAHADESK_ENGINE_KEY)")
	}

	if err := os.MkdirAll(*dataDir, 0o700); err != nil {
		log.Fatalf("failed to create data-dir: %v", err)
	}

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()

	eng, err := newEngine(ctx, *dataDir, apiKey)
	if err != nil {
		log.Fatalf("failed to initialize engine: %v", err)
	}
	defer eng.Close()

	go eng.startWhatsApp(ctx)

	mux := http.NewServeMux()
	mux.HandleFunc("/ping", func(w http.ResponseWriter, r *http.Request) {
		writeJSON(w, http.StatusOK, map[string]string{"status": "ok"})
	})
	mux.HandleFunc("/ws", eng.handleWS)
	mux.HandleFunc("/api/sessions", eng.withAuth(eng.handleSessions))
	mux.HandleFunc("/api/sessions/default/start", eng.withAuth(eng.handleStartSession))
	mux.HandleFunc("/api/sessions/default/logout", eng.withAuth(eng.handleLogoutSession))
	mux.HandleFunc("/api/sendText", eng.withAuth(eng.handleSendText))
	mux.HandleFunc("/api/default/", eng.withAuth(eng.handleDefaultSessionRoutes))

	srv := &http.Server{
		Addr:              *listenAddr,
		Handler:           mux,
		ReadHeaderTimeout: 10 * time.Second,
	}

	ln, err := net.Listen("tcp", *listenAddr)
	if err != nil {
		log.Fatalf("listen failed: %v", err)
	}
	log.Printf("wahadesk-engine listening on http://%s", ln.Addr().String())

	sigCh := make(chan os.Signal, 1)
	signal.Notify(sigCh, os.Interrupt, syscall.SIGTERM)
	go func() {
		<-sigCh
		cancel()
		shutCtx, shutCancel := context.WithTimeout(context.Background(), 3*time.Second)
		defer shutCancel()
		_ = srv.Shutdown(shutCtx)
	}()

	if err := srv.Serve(ln); err != nil && err != http.ErrServerClosed {
		log.Fatalf("http server error: %v", err)
	}
}

func newEngine(ctx context.Context, dataDir, apiKey string) (*Engine, error) {
	sessionPath := filepath.Join(dataDir, "engine-session.db")
	sessionDSN := fmt.Sprintf("file:%s?_pragma=foreign_keys(1)&_pragma=journal_mode(WAL)&_pragma=busy_timeout(5000)", filepath.ToSlash(sessionPath))
	rawSessionDB, err := sql.Open("sqlite", sessionDSN)
	if err != nil {
		return nil, err
	}
	rawSessionDB.SetMaxOpenConns(1)

	container := sqlstore.NewWithDB(rawSessionDB, "sqlite3", nil)
	if err := container.Upgrade(ctx); err != nil {
		return nil, fmt.Errorf("upgrade whatsmeow store: %w", err)
	}
	deviceStore, err := container.GetFirstDevice(ctx)
	if err != nil {
		return nil, fmt.Errorf("get device: %w", err)
	}

	cachePath := filepath.Join(dataDir, "engine-cache.db")
	cacheDSN := fmt.Sprintf("file:%s?_pragma=foreign_keys(1)&_pragma=journal_mode(WAL)&_pragma=busy_timeout(5000)", filepath.ToSlash(cachePath))
	cacheDB, err := sql.Open("sqlite", cacheDSN)
	if err != nil {
		return nil, err
	}
	cacheDB.SetMaxOpenConns(1)

	if err := initCacheSchema(cacheDB); err != nil {
		return nil, err
	}

	client := whatsmeow.NewClient(deviceStore, nil)
	eng := &Engine{
		apiKey:    apiKey,
		dataDir:   dataDir,
		status:    "STARTING",
		client:    client,
		cacheDB:   cacheDB,
		wsClients: make(map[*websocket.Conn]struct{}),
	}
	client.AddEventHandler(eng.onWAEvent)
	return eng, nil
}

func initCacheSchema(db *sql.DB) error {
	_, err := db.Exec(`
		CREATE TABLE IF NOT EXISTS chats (
			chat_id TEXT PRIMARY KEY NOT NULL,
			name TEXT NOT NULL,
			unread_count INTEGER NOT NULL DEFAULT 0,
			last_message_ts INTEGER NOT NULL DEFAULT 0,
			last_message_body TEXT NOT NULL DEFAULT ''
		);
		CREATE TABLE IF NOT EXISTS messages (
			message_id TEXT PRIMARY KEY NOT NULL,
			chat_id TEXT NOT NULL,
			from_jid TEXT NOT NULL,
			to_jid TEXT NOT NULL,
			from_me INTEGER NOT NULL DEFAULT 0,
			body TEXT NOT NULL,
			msg_type TEXT NOT NULL DEFAULT 'text',
			timestamp INTEGER NOT NULL DEFAULT 0
		);
		CREATE INDEX IF NOT EXISTS idx_messages_chat_ts ON messages(chat_id, timestamp DESC);
	`)
	return err
}

func (e *Engine) Close() {
	if e.client != nil {
		e.client.Disconnect()
	}
	if e.cacheDB != nil {
		_ = e.cacheDB.Close()
	}
}

func (e *Engine) setStatus(status string) {
	e.mu.Lock()
	e.status = status
	if status == "WORKING" {
		e.latestQR = ""
	}
	e.mu.Unlock()
	e.broadcast(wsEnvelope{
		ID:      fmt.Sprintf("status-%d", time.Now().UnixNano()),
		Event:   "session.status",
		Session: "default",
		Payload: map[string]string{"status": status},
	})
}

func (e *Engine) startWhatsApp(ctx context.Context) {
	if e.client.Store.ID == nil {
		qrChan, err := e.client.GetQRChannel(ctx)
		if err != nil {
			log.Printf("qr channel error: %v", err)
			e.setStatus("FAILED")
			return
		}
		if err := e.client.Connect(); err != nil {
			log.Printf("connect error: %v", err)
			e.setStatus("FAILED")
			return
		}
		for evt := range qrChan {
			switch evt.Event {
			case "code":
				e.mu.Lock()
				e.latestQR = evt.Code
				e.status = "SCAN_QR_CODE"
				e.mu.Unlock()
				e.broadcast(wsEnvelope{
					ID:      fmt.Sprintf("qr-%d", time.Now().UnixNano()),
					Event:   "session.status",
					Session: "default",
					Payload: map[string]string{"status": "SCAN_QR_CODE"},
				})
			case "success":
				e.setStatus("WORKING")
			case "timeout":
				e.mu.Lock()
				e.latestQR = ""
				e.mu.Unlock()
				e.setStatus("STOPPED")
			}
		}
	} else {
		if err := e.client.Connect(); err != nil {
			log.Printf("reconnect error: %v", err)
			e.setStatus("FAILED")
		}
	}
}

func (e *Engine) resolveChatName(chatID, fallback string) string {
	if fallback != "" && fallback != chatID {
		return fallback
	}
	if e.client != nil && e.client.Store != nil && e.client.Store.Contacts != nil {
		if jid, err := types.ParseJID(chatID); err == nil {
			if info, err := e.client.Store.Contacts.GetContact(context.Background(), jid); err == nil && info.Found {
				if info.FullName != "" {
					return info.FullName
				}
				if info.PushName != "" {
					return info.PushName
				}
				if info.BusinessName != "" {
					return info.BusinessName
				}
			}
		}
	}
	if idx := strings.IndexByte(chatID, '@'); idx > 0 {
		return chatID[:idx]
	}
	return chatID
}

func (e *Engine) onWAEvent(rawEvt any) {
	switch evt := rawEvt.(type) {
	case *events.Connected:
		e.setStatus("WORKING")
	case *events.Disconnected:
		e.setStatus("STARTING")
	case *events.LoggedOut:
		e.mu.Lock()
		e.latestQR = ""
		e.mu.Unlock()
		e.setStatus("STOPPED")
	case *events.Message:
		body := extractText(evt.Message)
		if body == "" {
			return
		}
		chatID := evt.Info.Chat.ToNonAD().String()
		fromJID := evt.Info.Sender.ToNonAD().String()
		toJID := chatID
		if !evt.Info.IsFromMe && e.client.Store.ID != nil {
			toJID = e.client.Store.ID.ToNonAD().String()
		}
		ts := evt.Info.Timestamp.Unix()
		msgID := evt.Info.ID
		fallbackName := evt.Info.PushName
		if evt.Info.IsFromMe {
			fallbackName = ""
		}
		name := e.resolveChatName(chatID, fallbackName)
		e.saveMessage(msgID, chatID, name, fromJID, toJID, evt.Info.IsFromMe, body, ts, -1)
		e.broadcast(wsEnvelope{
			ID:      msgID,
			Event:   "message",
			Session: "default",
			Payload: map[string]any{
				"id":        msgID,
				"from":      chatID,
				"to":        chatID,
				"fromMe":    evt.Info.IsFromMe,
				"body":      body,
				"timestamp": ts,
				"ack":       1,
				"type":      "text",
			},
		})
	case *events.HistorySync:
		if evt.Data == nil {
			return
		}
		syncedCount := 0
		for _, conv := range evt.Data.GetConversations() {
			chatID := conv.GetID()
			if chatID == "" || strings.HasSuffix(chatID, "@broadcast") {
				continue
			}
			rawName := conv.GetName()
			if rawName == "" {
				rawName = conv.GetDisplayName()
			}
			name := e.resolveChatName(chatID, rawName)
			unread := int64(conv.GetUnreadCount())

			var lastTS int64
			var lastBody string
			for _, hm := range conv.GetMessages() {
				wm := hm.GetMessage()
				if wm == nil {
					continue
				}
				body := extractText(wm.GetMessage())
				if body == "" {
					continue
				}
				key := wm.GetKey()
				msgID := key.GetID()
				if msgID == "" {
					continue
				}
				fromMe := key.GetFromMe()
				ts := int64(wm.GetMessageTimestamp())
				if ts >= lastTS {
					lastTS = ts
					lastBody = body
				}
				e.saveMessage(msgID, chatID, name, chatID, chatID, fromMe, body, ts, unread)
				syncedCount++
			}
			if lastTS == 0 && conv.GetConversationTimestamp() > 0 {
				lastTS = int64(conv.GetConversationTimestamp())
				_, _ = e.cacheDB.Exec(`
					INSERT INTO chats (chat_id, name, unread_count, last_message_ts, last_message_body)
					VALUES (?, ?, ?, ?, ?)
					ON CONFLICT(chat_id) DO UPDATE SET
						name = CASE WHEN excluded.name != '' THEN excluded.name ELSE chats.name END,
						unread_count = excluded.unread_count,
						last_message_ts = MAX(chats.last_message_ts, excluded.last_message_ts)
				`, chatID, name, unread, lastTS, lastBody)
			}
		}
		// Notify desktop UI immediately so chat list auto-refreshes after HistorySync!
		e.broadcast(wsEnvelope{
			ID:      fmt.Sprintf("history-%d", time.Now().UnixNano()),
			Event:   "history.synced",
			Session: "default",
			Payload: map[string]any{
				"status":   "WORKING",
				"messages": syncedCount,
			},
		})
	}
}

func extractText(m *waE2E.Message) string {
	if m == nil {
		return ""
	}
	if s := m.GetConversation(); s != "" {
		return s
	}
	if ext := m.GetExtendedTextMessage(); ext != nil && ext.GetText() != "" {
		return ext.GetText()
	}
	if img := m.GetImageMessage(); img != nil {
		if cap := img.GetCaption(); cap != "" {
			return "[Foto] " + cap
		}
		return "[Foto]"
	}
	if vid := m.GetVideoMessage(); vid != nil {
		if cap := vid.GetCaption(); cap != "" {
			return "[Video] " + cap
		}
		return "[Video]"
	}
	if doc := m.GetDocumentMessage(); doc != nil {
		if cap := doc.GetCaption(); cap != "" {
			return "[Dokumen] " + cap
		}
		return "[Dokumen]"
	}
	if m.GetAudioMessage() != nil {
		return "[Pesan Suara]"
	}
	if m.GetStickerMessage() != nil {
		return "[Stiker]"
	}
	return ""
}

func (e *Engine) saveMessage(msgID, chatID, chatName, fromJID, toJID string, fromMe bool, body string, ts int64, explicitUnread int64) {
	fromMeInt := 0
	unreadInc := int64(1)
	if fromMe {
		fromMeInt = 1
		unreadInc = 0
	}
	_, _ = e.cacheDB.Exec(`
		INSERT INTO messages (message_id, chat_id, from_jid, to_jid, from_me, body, msg_type, timestamp)
		VALUES (?, ?, ?, ?, ?, ?, 'text', ?)
		ON CONFLICT(message_id) DO UPDATE SET body = excluded.body
	`, msgID, chatID, fromJID, toJID, fromMeInt, body, ts)

	if explicitUnread >= 0 {
		_, _ = e.cacheDB.Exec(`
			INSERT INTO chats (chat_id, name, unread_count, last_message_ts, last_message_body)
			VALUES (?, ?, ?, ?, ?)
			ON CONFLICT(chat_id) DO UPDATE SET
				name = CASE WHEN excluded.name != '' AND excluded.name != excluded.chat_id THEN excluded.name ELSE chats.name END,
				unread_count = excluded.unread_count,
				last_message_ts = MAX(chats.last_message_ts, excluded.last_message_ts),
				last_message_body = CASE WHEN excluded.last_message_ts >= chats.last_message_ts THEN excluded.last_message_body ELSE chats.last_message_body END
		`, chatID, chatName, explicitUnread, ts, body)
	} else {
		_, _ = e.cacheDB.Exec(`
			INSERT INTO chats (chat_id, name, unread_count, last_message_ts, last_message_body)
			VALUES (?, ?, ?, ?, ?)
			ON CONFLICT(chat_id) DO UPDATE SET
				name = CASE WHEN chats.name = chats.chat_id AND excluded.name != excluded.chat_id THEN excluded.name ELSE chats.name END,
				unread_count = chats.unread_count + ?,
				last_message_ts = MAX(chats.last_message_ts, excluded.last_message_ts),
				last_message_body = CASE WHEN excluded.last_message_ts >= chats.last_message_ts THEN excluded.last_message_body ELSE chats.last_message_body END
		`, chatID, chatName, unreadInc, ts, body, unreadInc)
	}
}

func (e *Engine) checkKey(candidate string) bool {
	if len(candidate) != len(e.apiKey) {
		return false
	}
	return subtle.ConstantTimeCompare([]byte(candidate), []byte(e.apiKey)) == 1
}

func (e *Engine) withAuth(next http.HandlerFunc) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		if !e.checkKey(r.Header.Get("X-Api-Key")) {
			writeJSON(w, http.StatusUnauthorized, map[string]string{"error": "unauthorized"})
			return
		}
		next(w, r)
	}
}

func (e *Engine) handleSessions(w http.ResponseWriter, r *http.Request) {
	e.mu.RLock()
	status := e.status
	e.mu.RUnlock()

	var me any = nil
	if e.client.Store.ID != nil {
		me = map[string]any{
			"id":       e.client.Store.ID.ToNonAD().String(),
			"pushName": e.client.Store.PushName,
		}
	}

	writeJSON(w, http.StatusOK, []map[string]any{
		{
			"name":   "default",
			"status": status,
			"engine": map[string]string{"engine": "EMBEDDED-WHATSMEOW"},
			"me":     me,
		},
	})
}

func (e *Engine) handleStartSession(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return
	}
	if !e.client.IsConnected() {
		go e.startWhatsApp(context.Background())
	}
	writeJSON(w, http.StatusOK, map[string]string{"status": "starting"})
}

func (e *Engine) handleLogoutSession(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return
	}
	if e.client.IsLoggedIn() {
		_ = e.client.Logout(context.Background())
	}
	e.client.Disconnect()
	e.setStatus("STOPPED")
	writeJSON(w, http.StatusOK, map[string]string{"status": "logged_out"})
}

func (e *Engine) handleDefaultSessionRoutes(w http.ResponseWriter, r *http.Request) {
	sub := strings.TrimPrefix(r.URL.Path, "/api/default/")
	switch {
	case sub == "auth/qr":
		e.mu.RLock()
		qr := e.latestQR
		e.mu.RUnlock()
		if qr == "" {
			writeJSON(w, http.StatusNotFound, map[string]string{"error": "QR belum tersedia"})
			return
		}
		writeJSON(w, http.StatusOK, map[string]string{"value": qr})

	case sub == "chats/overview":
		limit := parseBoundedInt(r.URL.Query().Get("limit"), 50, 1, 50)
		offset := parseBoundedInt(r.URL.Query().Get("offset"), 0, 0, 100000)
		rows, err := e.cacheDB.Query(`
			SELECT chat_id, name, unread_count, last_message_ts, last_message_body
			FROM chats ORDER BY last_message_ts DESC LIMIT ? OFFSET ?
		`, limit, offset)
		if err != nil {
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": err.Error()})
			return
		}
		defer rows.Close()
		out := make([]map[string]any, 0)
		for rows.Next() {
			var id, name, body string
			var unread, ts int64
			if err := rows.Scan(&id, &name, &unread, &ts, &body); err == nil {
				resolvedName := e.resolveChatName(id, name)
				out = append(out, map[string]any{
					"id":          id,
					"name":        resolvedName,
					"unreadCount": unread,
					"lastMessage": map[string]any{
						"body":      body,
						"timestamp": ts,
					},
				})
			}
		}
		writeJSON(w, http.StatusOK, out)

	case strings.HasPrefix(sub, "chats/") && strings.HasSuffix(sub, "/messages"):
		chatID := strings.TrimSuffix(strings.TrimPrefix(sub, "chats/"), "/messages")
		limit := parseBoundedInt(r.URL.Query().Get("limit"), 50, 1, 50)
		sinceTS := int64(parseBoundedInt(r.URL.Query().Get("filter.timestamp.gte"), 0, 0, 2147483647))
		rows, err := e.cacheDB.Query(`
			SELECT message_id, from_jid, to_jid, from_me, body, msg_type, timestamp
			FROM messages
			WHERE chat_id = ? AND timestamp >= ?
			ORDER BY timestamp DESC LIMIT ?
		`, chatID, sinceTS, limit)
		if err != nil {
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": err.Error()})
			return
		}
		defer rows.Close()
		out := make([]map[string]any, 0)
		for rows.Next() {
			var id, from, to, body, mtype string
			var fromMe int
			var ts int64
			if err := rows.Scan(&id, &from, &to, &fromMe, &body, &mtype, &ts); err == nil {
				out = append(out, map[string]any{
					"id":        id,
					"from":      chatID,
					"to":        chatID,
					"fromMe":    fromMe != 0,
					"body":      body,
					"timestamp": ts,
					"ack":       1,
					"type":      mtype,
				})
			}
		}
		writeJSON(w, http.StatusOK, out)

	default:
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "endpoint not found"})
	}
}

func (e *Engine) handleSendText(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return
	}
	var req struct {
		ChatID string `json:"chatId"`
		Text   string `json:"text"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(&req); err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid json"})
		return
	}
	if strings.TrimSpace(req.ChatID) == "" || strings.TrimSpace(req.Text) == "" {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "chatId and text required"})
		return
	}

	jid, err := parseTargetJID(req.ChatID)
	if err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": err.Error()})
		return
	}

	resp, err := e.client.SendMessage(r.Context(), jid, &waE2E.Message{
		Conversation: proto.String(req.Text),
	})
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": err.Error()})
		return
	}

	chatStr := jid.ToNonAD().String()
	name := e.resolveChatName(chatStr, "")
	e.saveMessage(resp.ID, chatStr, name, chatStr, chatStr, true, req.Text, resp.Timestamp.Unix(), -1)
	writeJSON(w, http.StatusOK, map[string]string{"id": resp.ID})
}

func parseTargetJID(raw string) (types.JID, error) {
	clean := strings.TrimSpace(raw)
	if !strings.Contains(clean, "@") {
		clean = strings.TrimPrefix(clean, "+")
		return types.NewJID(clean, types.DefaultUserServer), nil
	}
	clean = strings.ReplaceAll(clean, "@c.us", "@s.whatsapp.net")
	return types.ParseJID(clean)
}

var upgrader = websocket.Upgrader{
	CheckOrigin: func(r *http.Request) bool { return true },
}

func (e *Engine) handleWS(w http.ResponseWriter, r *http.Request) {
	key := r.Header.Get("X-Api-Key")
	if key == "" {
		key = r.URL.Query().Get("x-api-key")
	}
	if !e.checkKey(key) {
		writeJSON(w, http.StatusUnauthorized, map[string]string{"error": "unauthorized"})
		return
	}
	conn, err := upgrader.Upgrade(w, r, nil)
	if err != nil {
		return
	}
	e.wsMu.Lock()
	e.wsClients[conn] = struct{}{}
	e.wsMu.Unlock()

	defer func() {
		e.wsMu.Lock()
		delete(e.wsClients, conn)
		e.wsMu.Unlock()
		_ = conn.Close()
	}()

	for {
		if _, _, err := conn.ReadMessage(); err != nil {
			return
		}
	}
}

func (e *Engine) broadcast(env wsEnvelope) {
	data, err := json.Marshal(env)
	if err != nil {
		return
	}
	e.wsMu.Lock()
	defer e.wsMu.Unlock()
	for conn := range e.wsClients {
		_ = conn.SetWriteDeadline(time.Now().Add(5 * time.Second))
		if err := conn.WriteMessage(websocket.TextMessage, data); err != nil {
			_ = conn.Close()
			delete(e.wsClients, conn)
		}
	}
}

func parseBoundedInt(raw string, def, min, max int) int {
	v, err := strconv.Atoi(raw)
	if err != nil {
		return def
	}
	if v < min {
		return min
	}
	if v > max {
		return max
	}
	return v
}

func writeJSON(w http.ResponseWriter, status int, v any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(v)
}
