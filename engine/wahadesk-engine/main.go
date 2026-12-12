package main

import (
	"context"
	"crypto/sha256"
	"crypto/subtle"
	"database/sql"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"os"
	"os/signal"
	"path/filepath"
	"regexp"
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

const maxMediaBytes = 25 * 1024 * 1024 // 25 MB (FR-011)

var sessionNameRe = regexp.MustCompile(`^[A-Za-z0-9_-]{1,64}$`)

type SessionRunner struct {
	name     string
	mu       sync.RWMutex
	status   string
	latestQR string
	client   *whatsmeow.Client
	dbPath   string
	cancel   context.CancelFunc
}

type Engine struct {
	mu       sync.RWMutex
	apiKey   string
	dataDir  string
	mediaDir string
	cacheDB  *sql.DB
	sessions map[string]*SessionRunner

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
	mediaDir := flag.String("media-dir", "", "Optional custom directory for downloaded media & stickers")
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
	resolvedMediaDir := strings.TrimSpace(*mediaDir)
	if resolvedMediaDir == "" {
		resolvedMediaDir = filepath.Join(filepath.Dir(*dataDir), "media")
	}
	_ = os.MkdirAll(resolvedMediaDir, 0o700)
	_ = os.MkdirAll(filepath.Join(resolvedMediaDir, "stickers"), 0o700)
	_ = os.MkdirAll(filepath.Join(resolvedMediaDir, "avatars"), 0o700)

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()

	eng, err := newEngine(ctx, *dataDir, resolvedMediaDir, apiKey)
	if err != nil {
		log.Fatalf("failed to initialize engine: %v", err)
	}
	defer eng.Close()

	mux := http.NewServeMux()
	mux.HandleFunc("/ping", func(w http.ResponseWriter, r *http.Request) {
		writeJSON(w, http.StatusOK, map[string]string{"status": "ok"})
	})
	mux.HandleFunc("/ws", eng.handleWS)
	mux.HandleFunc("/api/capabilities", eng.withAuth(eng.handleCapabilities))
	mux.HandleFunc("/api/sessions", eng.withAuth(eng.handleSessions))
	mux.HandleFunc("/api/sessions/", eng.withAuth(eng.handleSessionActions))
	mux.HandleFunc("/api/sendText", eng.withAuth(eng.handleSendText))
	mux.HandleFunc("/api/sendMedia", eng.withAuth(eng.handleSendMedia))
	mux.HandleFunc("/api/react", eng.withAuth(eng.handleReact))
	mux.HandleFunc("/api/stickers/", eng.withAuth(eng.handleServeSticker))
	mux.HandleFunc("/api/", eng.withAuth(eng.handleSessionScopedRoutes))

	srv := &http.Server{
		Addr:              *listenAddr,
		Handler:           mux,
		ReadHeaderTimeout: 10 * time.Second,
	}

	ln, err := net.Listen("tcp", *listenAddr)
	if err != nil {
		log.Fatalf("listen failed: %v", err)
	}
	actualAddr := ln.Addr().String()
	fmt.Printf("WAHADESK_ENGINE_LISTENING=http://%s\n", actualAddr)
	_ = os.Stdout.Sync()
	log.Printf("wahadesk-engine listening on http://%s", actualAddr)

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

func newEngine(ctx context.Context, dataDir, mediaDir, apiKey string) (*Engine, error) {
	cachePath := filepath.Join(dataDir, "engine-cache-v2.db")
	cacheDSN := fmt.Sprintf("file:%s?_pragma=foreign_keys(1)&_pragma=journal_mode(WAL)&_pragma=busy_timeout(5000)", filepath.ToSlash(cachePath))
	cacheDB, err := sql.Open("sqlite", cacheDSN)
	if err != nil {
		return nil, err
	}
	cacheDB.SetMaxOpenConns(1)

	if err := initCacheSchema(cacheDB); err != nil {
		return nil, err
	}

	eng := &Engine{
		apiKey:    apiKey,
		dataDir:   dataDir,
		mediaDir:  mediaDir,
		cacheDB:   cacheDB,
		sessions:  make(map[string]*SessionRunner),
		wsClients: make(map[*websocket.Conn]struct{}),
	}

	eng.migrateLegacyCacheIfNeeded()

	discovered := []string{"default"}
	if entries, err := os.ReadDir(dataDir); err == nil {
		for _, entry := range entries {
			name := entry.Name()
			if strings.HasPrefix(name, "engine-session-") && strings.HasSuffix(name, ".db") {
				sess := strings.TrimSuffix(strings.TrimPrefix(name, "engine-session-"), ".db")
				if sess != "" && sess != "default" && sessionNameRe.MatchString(sess) {
					discovered = append(discovered, sess)
				}
			}
		}
	}

	for _, sessName := range discovered {
		if _, err := eng.ensureSession(ctx, sessName); err != nil {
			log.Printf("failed to boot session %s: %v", sessName, err)
		}
	}

	return eng, nil
}

func (e *Engine) migrateLegacyCacheIfNeeded() {
	var count int
	_ = e.cacheDB.QueryRow(`SELECT COUNT(*) FROM chats`).Scan(&count)
	if count > 0 {
		return
	}
	legacyPath := filepath.Join(e.dataDir, "engine-cache.db")
	if _, err := os.Stat(legacyPath); err != nil {
		return
	}
	legacyDSN := fmt.Sprintf("file:%s?mode=ro&_pragma=busy_timeout(3000)", filepath.ToSlash(legacyPath))
	ldb, err := sql.Open("sqlite", legacyDSN)
	if err != nil {
		return
	}
	defer ldb.Close()

	if rows, err := ldb.Query(`SELECT chat_id, name, unread_count, last_message_ts, last_message_body FROM chats`); err == nil {
		for rows.Next() {
			var id, name, body string
			var unread, ts int64
			if rows.Scan(&id, &name, &unread, &ts, &body) == nil {
				var isChan int64 = 0
				if strings.HasSuffix(id, "@newsletter") {
					isChan = 1
				}
				_, _ = e.cacheDB.Exec(`
					INSERT OR IGNORE INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body, is_channel)
					VALUES ('default', ?, ?, ?, ?, ?, ?)
				`, id, name, unread, ts, body, isChan)
			}
		}
		rows.Close()
	}
	if rows, err := ldb.Query(`SELECT message_id, chat_id, from_jid, to_jid, from_me, body, msg_type, timestamp FROM messages`); err == nil {
		for rows.Next() {
			var mid, cid, from, to, body, mtype string
			var fromMe int
			var ts int64
			if rows.Scan(&mid, &cid, &from, &to, &fromMe, &body, &mtype, &ts) == nil {
				_, _ = e.cacheDB.Exec(`
					INSERT OR IGNORE INTO messages (session_name, message_id, chat_id, from_jid, to_jid, from_me, body, msg_type, timestamp)
					VALUES ('default', ?, ?, ?, ?, ?, ?, ?, ?)
				`, mid, cid, from, to, fromMe, body, mtype, ts)
			}
		}
		rows.Close()
	}
}

func initCacheSchema(db *sql.DB) error {
	_, err := db.Exec(`
		CREATE TABLE IF NOT EXISTS chats (
			session_name TEXT NOT NULL,
			chat_id TEXT NOT NULL,
			name TEXT NOT NULL,
			unread_count INTEGER NOT NULL DEFAULT 0,
			last_message_ts INTEGER NOT NULL DEFAULT 0,
			last_message_body TEXT NOT NULL DEFAULT '',
			is_archived INTEGER NOT NULL DEFAULT 0,
			is_pinned INTEGER NOT NULL DEFAULT 0,
			is_channel INTEGER NOT NULL DEFAULT 0,
			PRIMARY KEY (session_name, chat_id)
		);
		CREATE TABLE IF NOT EXISTS messages (
			session_name TEXT NOT NULL,
			message_id TEXT NOT NULL,
			chat_id TEXT NOT NULL,
			from_jid TEXT NOT NULL,
			to_jid TEXT NOT NULL,
			from_me INTEGER NOT NULL DEFAULT 0,
			body TEXT NOT NULL,
			msg_type TEXT NOT NULL DEFAULT 'text',
			media_mime TEXT NOT NULL DEFAULT '',
			media_filename TEXT NOT NULL DEFAULT '',
			media_local_path TEXT NOT NULL DEFAULT '',
			media_proto_b64 TEXT NOT NULL DEFAULT '',
			media_thumb_b64 TEXT NOT NULL DEFAULT '',
			timestamp INTEGER NOT NULL DEFAULT 0,
			PRIMARY KEY (session_name, message_id)
		);
		CREATE INDEX IF NOT EXISTS idx_messages_sess_chat_ts ON messages(session_name, chat_id, timestamp DESC);

		CREATE TABLE IF NOT EXISTS stickers (
			sha256 TEXT PRIMARY KEY NOT NULL,
			session_name TEXT NOT NULL,
			local_path TEXT NOT NULL,
			mimetype TEXT NOT NULL DEFAULT 'image/webp',
			is_favorite INTEGER NOT NULL DEFAULT 0,
			updated_at INTEGER NOT NULL DEFAULT 0
		);
	`)
	if err != nil {
		return err
	}
	// Idempotent schema upgrades for existing engine-cache-v2.db files
	for _, alter := range []string{
		`ALTER TABLE chats ADD COLUMN is_archived INTEGER NOT NULL DEFAULT 0`,
		`ALTER TABLE chats ADD COLUMN is_pinned INTEGER NOT NULL DEFAULT 0`,
		`ALTER TABLE chats ADD COLUMN is_channel INTEGER NOT NULL DEFAULT 0`,
		`ALTER TABLE messages ADD COLUMN media_thumb_b64 TEXT NOT NULL DEFAULT ''`,
		`ALTER TABLE messages ADD COLUMN sender_name TEXT NOT NULL DEFAULT ''`,
		`ALTER TABLE messages ADD COLUMN sender_phone TEXT NOT NULL DEFAULT ''`,
		`ALTER TABLE messages ADD COLUMN quoted_id TEXT NOT NULL DEFAULT ''`,
		`ALTER TABLE messages ADD COLUMN quoted_sender TEXT NOT NULL DEFAULT ''`,
		`ALTER TABLE messages ADD COLUMN quoted_body TEXT NOT NULL DEFAULT ''`,
		`ALTER TABLE messages ADD COLUMN reaction TEXT NOT NULL DEFAULT ''`,
		`ALTER TABLE messages ADD COLUMN ack INTEGER NOT NULL DEFAULT 1`,
		`ALTER TABLE messages ADD COLUMN file_size INTEGER NOT NULL DEFAULT 0`,
		`ALTER TABLE messages ADD COLUMN duration_s INTEGER NOT NULL DEFAULT 0`,
		`ALTER TABLE messages ADD COLUMN expires_at INTEGER NOT NULL DEFAULT 0`,
	} {
		_, _ = db.Exec(alter)
	}
	return nil
}

func (e *Engine) sessionDBPath(sessionName string) string {
	if sessionName == "default" {
		return filepath.Join(e.dataDir, "engine-session.db")
	}
	return filepath.Join(e.dataDir, fmt.Sprintf("engine-session-%s.db", sessionName))
}

func (e *Engine) ensureSession(parentCtx context.Context, sessionName string) (*SessionRunner, error) {
	if !sessionNameRe.MatchString(sessionName) {
		return nil, fmt.Errorf("invalid session name")
	}

	e.mu.Lock()
	if existing, ok := e.sessions[sessionName]; ok {
		e.mu.Unlock()
		return existing, nil
	}
	e.mu.Unlock()

	dbPath := e.sessionDBPath(sessionName)
	sessionDSN := fmt.Sprintf("file:%s?_pragma=foreign_keys(1)&_pragma=journal_mode(WAL)&_pragma=busy_timeout(5000)", filepath.ToSlash(dbPath))
	rawSessionDB, err := sql.Open("sqlite", sessionDSN)
	if err != nil {
		return nil, err
	}
	rawSessionDB.SetMaxOpenConns(1)

	container := sqlstore.NewWithDB(rawSessionDB, "sqlite3", nil)
	if err := container.Upgrade(parentCtx); err != nil {
		return nil, fmt.Errorf("upgrade whatsmeow store: %w", err)
	}
	deviceStore, err := container.GetFirstDevice(parentCtx)
	if err != nil {
		return nil, fmt.Errorf("get device: %w", err)
	}

	sessCtx, cancel := context.WithCancel(parentCtx)
	client := whatsmeow.NewClient(deviceStore, nil)
	runner := &SessionRunner{
		name:   sessionName,
		status: "STARTING",
		client: client,
		dbPath: dbPath,
		cancel: cancel,
	}
	client.AddEventHandler(func(evt any) {
		e.onWAEvent(runner, evt)
	})

	e.mu.Lock()
	e.sessions[sessionName] = runner
	e.mu.Unlock()

	go e.startSessionWhatsApp(sessCtx, runner)
	return runner, nil
}

func (e *Engine) getSession(name string) (*SessionRunner, bool) {
	e.mu.RLock()
	defer e.mu.RUnlock()
	r, ok := e.sessions[name]
	return r, ok
}

func (e *Engine) Close() {
	e.mu.Lock()
	for _, r := range e.sessions {
		if r.cancel != nil {
			r.cancel()
		}
		if r.client != nil {
			r.client.Disconnect()
		}
	}
	e.mu.Unlock()
	if e.cacheDB != nil {
		_ = e.cacheDB.Close()
	}
}

func (e *Engine) setSessionStatus(r *SessionRunner, status string) {
	r.mu.Lock()
	r.status = status
	if status == "WORKING" {
		r.latestQR = ""
	}
	r.mu.Unlock()
	e.broadcast(wsEnvelope{
		ID:      fmt.Sprintf("status-%s-%d", r.name, time.Now().UnixNano()),
		Event:   "session.status",
		Session: r.name,
		Payload: map[string]string{"status": status},
	})
}

func (e *Engine) startSessionWhatsApp(ctx context.Context, r *SessionRunner) {
	if r.client.Store.ID == nil {
		qrChan, err := r.client.GetQRChannel(ctx)
		if err != nil {
			log.Printf("[%s] qr channel error: %v", r.name, err)
			e.setSessionStatus(r, "FAILED")
			return
		}
		if err := r.client.Connect(); err != nil {
			log.Printf("[%s] connect error: %v", r.name, err)
			e.setSessionStatus(r, "FAILED")
			return
		}
		for evt := range qrChan {
			switch evt.Event {
			case "code":
				r.mu.Lock()
				r.latestQR = evt.Code
				r.status = "SCAN_QR_CODE"
				r.mu.Unlock()
				e.broadcast(wsEnvelope{
					ID:      fmt.Sprintf("qr-%s-%d", r.name, time.Now().UnixNano()),
					Event:   "session.status",
					Session: r.name,
					Payload: map[string]string{"status": "SCAN_QR_CODE"},
				})
			case "success":
				e.setSessionStatus(r, "WORKING")
			case "timeout":
				r.mu.Lock()
				r.latestQR = ""
				r.mu.Unlock()
				e.setSessionStatus(r, "STOPPED")
			}
		}
	} else {
		if err := r.client.Connect(); err != nil {
			log.Printf("[%s] reconnect error: %v", r.name, err)
			e.setSessionStatus(r, "FAILED")
		}
	}
}

// / Syncs real group names and subscribed WhatsApp Channels (@newsletter) after connecting.
func (e *Engine) syncGroupsAndChannels(r *SessionRunner) {
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()

	updatedAny := false
	if groups, err := r.client.GetJoinedGroups(ctx); err == nil {
		for _, g := range groups {
			gid := g.JID.ToNonAD().String()
			gname := strings.TrimSpace(g.Name)
			if gid != "" && gname != "" {
				_, _ = e.cacheDB.Exec(`
					INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body)
					VALUES (?, ?, ?, 0, 0, '')
					ON CONFLICT(session_name, chat_id) DO UPDATE SET name = excluded.name
				`, r.name, gid, gname)
				updatedAny = true
			}
		}
	}

	if newsletters, err := r.client.GetSubscribedNewsletters(ctx); err == nil {
		for _, nl := range newsletters {
			nid := nl.ID.ToNonAD().String()
			nname := strings.TrimSpace(nl.ThreadMeta.Name.Text)
			if nname == "" {
				nname = nid
			}
			if nid != "" {
				_, _ = e.cacheDB.Exec(`
					INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body, is_channel)
					VALUES (?, ?, ?, 0, 0, '', 1)
					ON CONFLICT(session_name, chat_id) DO UPDATE SET
						name = excluded.name,
						is_channel = 1
				`, r.name, nid, nname)
				updatedAny = true
			}
		}
	}

	if updatedAny {
		e.broadcast(wsEnvelope{
			ID:      fmt.Sprintf("groups-%s-%d", r.name, time.Now().UnixNano()),
			Event:   "history.synced",
			Session: r.name,
			Payload: map[string]any{"status": "WORKING"},
		})
	}
}

func (e *Engine) resolveChatName(r *SessionRunner, chatID, fallback string) string {
	if fallback != "" && fallback != chatID && !strings.HasSuffix(fallback, "@g.us") && !strings.HasSuffix(fallback, "@s.whatsapp.net") {
		return fallback
	}
	if r != nil && r.client != nil && r.client.Store != nil && r.client.Store.Contacts != nil {
		if jid, err := types.ParseJID(chatID); err == nil {
			if info, err := r.client.Store.Contacts.GetContact(context.Background(), jid); err == nil && info.Found {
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

type extractedMedia struct {
	msgType       string
	body          string
	mime          string
	filename      string
	fileSize      int64
	durationS     int64
	protoB64      string
	thumbB64      string
	quotedID      string
	quotedSender  string
	quotedBody    string
	isViewOnce    bool
	ephemeralSecs int64
}

// canonicalParticipantJID memvalidasi JID pengguna (PN/LID/hosted/bot),
// membuang suffix device dan memetakan @c.us lama. Nama tampilan -> "".
func canonicalParticipantJID(raw string) string {
	raw = strings.TrimSpace(raw)
	at := strings.LastIndexByte(raw, '@')
	if at <= 0 {
		return ""
	}
	user := raw[:at]
	if idx := strings.IndexByte(user, ':'); idx >= 0 {
		user = user[:idx]
	}
	server := strings.ToLower(strings.TrimSpace(raw[at+1:]))
	switch server {
	case types.DefaultUserServer, types.LegacyUserServer, types.HiddenUserServer,
		types.HostedServer, types.HostedLIDServer, types.BotServer,
		types.MessengerServer, types.InteropServer:
	default:
		return ""
	}
	if user == "" {
		return ""
	}
	for _, c := range user {
		if !(c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= '0' && c <= '9' ||
			c == '.' || c == '_' || c == '-') {
			return ""
		}
	}
	if server == types.LegacyUserServer {
		server = types.DefaultUserServer
	}
	return user + "@" + server
}

// quotedPreview membentuk pratinjau tampilan dari QuotedMessage apa pun tipenya.
func quotedPreview(qm *waE2E.Message) string {
	if qm == nil {
		return ""
	}
	switch {
	case qm.GetConversation() != "":
		return qm.GetConversation()
	case qm.GetExtendedTextMessage() != nil && qm.GetExtendedTextMessage().GetText() != "":
		return qm.GetExtendedTextMessage().GetText()
	case qm.GetImageMessage() != nil:
		return strings.TrimSpace("[Foto] " + qm.GetImageMessage().GetCaption())
	case qm.GetVideoMessage() != nil:
		label := "[Video]"
		if qm.GetVideoMessage().GetGifPlayback() {
			label = "[GIF]"
		}
		return strings.TrimSpace(label + " " + qm.GetVideoMessage().GetCaption())
	case qm.GetStickerMessage() != nil:
		return "[Stiker]"
	case qm.GetDocumentMessage() != nil:
		return strings.TrimSpace("[Dokumen] " + qm.GetDocumentMessage().GetFileName())
	case qm.GetAudioMessage() != nil:
		if qm.GetAudioMessage().GetPTT() {
			return "[Voice Note]"
		}
		return "[Audio]"
	case qm.GetLocationMessage() != nil:
		loc := qm.GetLocationMessage()
		name := loc.GetName()
		if name == "" {
			name = loc.GetAddress()
		}
		return strings.TrimSpace("[Lokasi] " + name)
	case qm.GetContactMessage() != nil:
		return strings.TrimSpace("[Kontak] " + qm.GetContactMessage().GetDisplayName())
	default:
		return ""
	}
}

// extractContextQuote mengembalikan (stanzaID, participantJID, pratinjau).
// Participant adalah JID utuh (termasuk @lid), bukan "+nomor"/nama; konversi
// ke tampilan terjadi di saveMessage lewat quotedSenderDisplay.
func extractContextQuote(ci *waE2E.ContextInfo) (string, string, string) {
	if ci == nil {
		return "", "", ""
	}
	return ci.GetStanzaID(),
		canonicalParticipantJID(ci.GetParticipant()),
		quotedPreview(ci.GetQuotedMessage())
}

func formatPhoneFromJID(jid string) string {
	user := jid
	if idx := strings.IndexByte(user, '@'); idx > 0 {
		user = user[:idx]
	}
	if idx := strings.IndexByte(user, ':'); idx > 0 {
		user = user[:idx]
	}
	if len(user) >= 10 && strings.HasPrefix(user, "62") {
		return fmt.Sprintf("+62 %s-%s-%s", user[2:5], user[5:9], user[9:])
	}
	if user != "" {
		return "+" + user
	}
	return ""
}

func extractMessageAndMedia(m *waE2E.Message) extractedMedia {
	if m == nil {
		return extractedMedia{}
	}
	if isViewOnceMessage(m) {
		return extractedMedia{isViewOnce: true}
	}
	ephemSecs := extractEphemeralSeconds(m)
	m = unwrapEphemeral(m)
	if m == nil {
		return extractedMedia{}
	}
	if s := m.GetConversation(); s != "" {
		return extractedMedia{msgType: "text", body: s, ephemeralSecs: ephemSecs}
	}
	if ext := m.GetExtendedTextMessage(); ext != nil && ext.GetText() != "" {
		qid, qs, qb := extractContextQuote(ext.GetContextInfo())
		return extractedMedia{msgType: "text", body: ext.GetText(), quotedID: qid, quotedSender: qs, quotedBody: qb, ephemeralSecs: ephemSecs}
	}
	if img := m.GetImageMessage(); img != nil {
		b, _ := proto.Marshal(img)
		body := "[Foto]"
		if cap := img.GetCaption(); cap != "" {
			body = cap
		}
		thumb := ""
		if len(img.GetJPEGThumbnail()) > 0 {
			thumb = base64.StdEncoding.EncodeToString(img.GetJPEGThumbnail())
		}
		qid, qs, qb := extractContextQuote(img.GetContextInfo())
		return extractedMedia{
			msgType:       "image",
			body:          body,
			mime:          img.GetMimetype(),
			fileSize:      int64(img.GetFileLength()),
			protoB64:      base64.StdEncoding.EncodeToString(b),
			thumbB64:      thumb,
			quotedID:      qid,
			quotedSender:  qs,
			quotedBody:    qb,
			ephemeralSecs: ephemSecs,
		}
	}
	if stk := m.GetStickerMessage(); stk != nil {
		b, _ := proto.Marshal(stk)
		qid, qs, qb := extractContextQuote(stk.GetContextInfo())
		return extractedMedia{
			msgType:      "sticker",
			body:         "[Stiker]",
			mime:         stk.GetMimetype(),
			protoB64:     base64.StdEncoding.EncodeToString(b),
			quotedID:     qid,
			quotedSender: qs,
			quotedBody:   qb,
		}
	}
	if vid := m.GetVideoMessage(); vid != nil {
		b, _ := proto.Marshal(vid)
		kind := "video"
		label := "[Video]"
		if vid.GetGifPlayback() {
			kind = "gif"
			label = "[GIF]"
		}
		body := label
		if cap := vid.GetCaption(); cap != "" {
			body = label + " " + cap
		}
		thumb := ""
		if len(vid.GetJPEGThumbnail()) > 0 {
			thumb = base64.StdEncoding.EncodeToString(vid.GetJPEGThumbnail())
		}
		qid, qs, qb := extractContextQuote(vid.GetContextInfo())
		return extractedMedia{
			msgType:       kind,
			body:          body,
			mime:          vid.GetMimetype(),
			fileSize:      int64(vid.GetFileLength()),
			durationS:     int64(vid.GetSeconds()),
			protoB64:      base64.StdEncoding.EncodeToString(b),
			thumbB64:      thumb,
			quotedID:      qid,
			quotedSender:  qs,
			quotedBody:    qb,
			ephemeralSecs: ephemSecs,
		}
	}
	if doc := m.GetDocumentMessage(); doc != nil {
		b, _ := proto.Marshal(doc)
		fname := doc.GetFileName()
		if fname == "" {
			fname = "dokumen"
		}
		body := fname
		if cap := doc.GetCaption(); cap != "" {
			body = fname + " — " + cap
		}
		qid, qs, qb := extractContextQuote(doc.GetContextInfo())
		return extractedMedia{
			msgType:       "document",
			body:          body,
			mime:          doc.GetMimetype(),
			filename:      fname,
			fileSize:      int64(doc.GetFileLength()),
			protoB64:      base64.StdEncoding.EncodeToString(b),
			quotedID:      qid,
			quotedSender:  qs,
			quotedBody:    qb,
			ephemeralSecs: ephemSecs,
		}
	}
	if aud := m.GetAudioMessage(); aud != nil {
		b, _ := proto.Marshal(aud)
		body := "[Voice Note]"
		if !aud.GetPTT() {
			body = "[Audio]"
		}
		qid, qs, qb := extractContextQuote(aud.GetContextInfo())
		return extractedMedia{
			msgType:       "audio",
			body:          body,
			mime:          aud.GetMimetype(),
			fileSize:      int64(aud.GetFileLength()),
			durationS:     int64(aud.GetSeconds()),
			protoB64:      base64.StdEncoding.EncodeToString(b),
			quotedID:      qid,
			quotedSender:  qs,
			quotedBody:    qb,
			ephemeralSecs: ephemSecs,
		}
	}
	if loc := m.GetLocationMessage(); loc != nil {
		b, _ := proto.Marshal(loc)
		name := loc.GetName()
		if name == "" {
			name = loc.GetAddress()
		}
		body := "[Lokasi]"
		if name != "" {
			body = "[Lokasi] " + name
		}
		qid, qs, qb := extractContextQuote(loc.GetContextInfo())
		return extractedMedia{
			msgType:      "location",
			body:         body,
			protoB64:     base64.StdEncoding.EncodeToString(b),
			quotedID:     qid,
			quotedSender: qs,
			quotedBody:   qb,
		}
	}
	if contact := m.GetContactMessage(); contact != nil {
		b, _ := proto.Marshal(contact)
		body := "[Kontak]"
		if dn := contact.GetDisplayName(); dn != "" {
			body = "[Kontak] " + dn
		}
		qid, qs, qb := extractContextQuote(contact.GetContextInfo())
		return extractedMedia{
			msgType:      "contact",
			body:         body,
			protoB64:     base64.StdEncoding.EncodeToString(b),
			quotedID:     qid,
			quotedSender: qs,
			quotedBody:   qb,
		}
	}
	return extractedMedia{}
}

func (e *Engine) onWAEvent(r *SessionRunner, rawEvt any) {
	switch evt := rawEvt.(type) {
	case *events.Connected:
		e.setSessionStatus(r, "WORKING")
		go e.syncGroupsAndChannels(r)
	case *events.Disconnected:
		e.setSessionStatus(r, "STARTING")
	case *events.LoggedOut:
		r.mu.Lock()
		r.latestQR = ""
		r.mu.Unlock()
		e.setSessionStatus(r, "STOPPED")
	case *events.Receipt:
		e.handleReceiptEvent(r, evt)
	case *events.Message:
		em := extractMessageAndMedia(evt.Message)
		if em.isViewOnce || em.body == "" {
			return
		}
		chatID := evt.Info.Chat.ToNonAD().String()
		fromJID := evt.Info.Sender.ToNonAD().String()
		toJID := chatID
		if !evt.Info.IsFromMe && r.client.Store.ID != nil {
			toJID = r.client.Store.ID.ToNonAD().String()
		}
		ts := evt.Info.Timestamp.Unix()
		msgID := evt.Info.ID
		fallbackName := evt.Info.PushName
		if evt.Info.IsFromMe {
			fallbackName = ""
		}
		name := e.resolveChatName(r, chatID, fallbackName)
		var isChan int64 = 0
		if strings.HasSuffix(chatID, "@newsletter") {
			isChan = 1
		}
		e.saveMessage(r.name, msgID, chatID, name, fromJID, toJID, evt.Info.IsFromMe, em, ts, -1, -1, -1, isChan)

		if em.msgType == "sticker" && em.protoB64 != "" {
			go e.downloadAndStoreMedia(r, msgID, em.msgType, em.mime, em.protoB64, true)
		}

		e.broadcast(wsEnvelope{
			ID:      msgID,
			Event:   "message",
			Session: r.name,
			Payload: map[string]any{
				"id":        msgID,
				"from":      chatID,
				"to":        chatID,
				"fromMe":    evt.Info.IsFromMe,
				"body":      em.body,
				"timestamp": ts,
				"ack":       1,
				"type":      em.msgType,
			},
		})
	case *events.HistorySync:
		if evt.Data == nil {
			return
		}
		syncedCount := 0
		var stickersToSync []struct {
			msgID, mime, protoB64 string
		}
		// Ingest real WhatsApp Status V3 updates from HistorySync
		for _, wm := range evt.Data.GetStatusV3Messages() {
			if wm == nil {
				continue
			}
			em := extractMessageAndMedia(wm.GetMessage())
			if em.body == "" {
				continue
			}
			key := wm.GetKey()
			msgID := key.GetID()
			if msgID == "" {
				continue
			}
			fromMe := key.GetFromMe()
			fromJID := wm.GetParticipant()
			if fromJID == "" {
				fromJID = key.GetParticipant()
			}
			if fromJID == "" {
				fromJID = key.GetRemoteJID()
			}
			ts := int64(wm.GetMessageTimestamp())
			e.saveMessage(r.name, msgID, "status@broadcast", "Status", fromJID, "status@broadcast", fromMe, em, ts, -1, 0, 0, 0)
		}

		for _, conv := range evt.Data.GetConversations() {
			chatID := conv.GetID()
			if chatID == "" || strings.HasSuffix(chatID, "@broadcast") {
				continue
			}
			rawName := conv.GetName()
			if rawName == "" {
				rawName = conv.GetDisplayName()
			}
			name := e.resolveChatName(r, chatID, rawName)
			unread := int64(conv.GetUnreadCount())
			var archived int64 = 0
			if conv.GetArchived() {
				archived = 1
			}
			var pinned int64 = 0
			if conv.GetPinned() > 0 {
				pinned = 1
			}
			var isChan int64 = 0
			if strings.HasSuffix(chatID, "@newsletter") {
				isChan = 1
			}

			var lastTS int64
			var lastBody string
			for _, hm := range conv.GetMessages() {
				wm := hm.GetMessage()
				if wm == nil {
					continue
				}
				em := extractMessageAndMedia(wm.GetMessage())
				if em.body == "" {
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
					lastBody = em.body
				}
				partJID := key.GetParticipant()
				if partJID == "" {
					partJID = chatID
				}
				e.saveMessage(r.name, msgID, chatID, name, partJID, chatID, fromMe, em, ts, unread, archived, pinned, isChan)
				if em.msgType == "sticker" && em.protoB64 != "" && len(stickersToSync) < 40 {
					stickersToSync = append(stickersToSync, struct {
						msgID, mime, protoB64 string
					}{msgID, em.mime, em.protoB64})
				}
				syncedCount++
			}
			if lastTS == 0 && conv.GetConversationTimestamp() > 0 {
				lastTS = int64(conv.GetConversationTimestamp())
				_, _ = e.cacheDB.Exec(`
					INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body, is_archived, is_pinned, is_channel)
					VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
					ON CONFLICT(session_name, chat_id) DO UPDATE SET
						name = CASE WHEN excluded.name != '' THEN excluded.name ELSE chats.name END,
						unread_count = excluded.unread_count,
						is_archived = excluded.is_archived,
						is_pinned = excluded.is_pinned,
						is_channel = excluded.is_channel,
						last_message_ts = MAX(chats.last_message_ts, excluded.last_message_ts)
				`, r.name, chatID, name, unread, lastTS, lastBody, archived, pinned, isChan)
			}
		}

		if len(stickersToSync) > 0 {
			go func() {
				for _, s := range stickersToSync {
					e.downloadAndStoreMedia(r, s.msgID, "sticker", s.mime, s.protoB64, true)
				}
			}()
		}

		e.broadcast(wsEnvelope{
			ID:      fmt.Sprintf("history-%s-%d", r.name, time.Now().UnixNano()),
			Event:   "history.synced",
			Session: r.name,
			Payload: map[string]any{
				"status":   "WORKING",
				"messages": syncedCount,
			},
		})
	}
}

// quotedSenderDisplay mengubah participant JID kutipan menjadi label tampilan
// untuk kolom quoted_sender (UI menampilkannya sebagai nama). Nilai yang
// sudah berupa nama tampilan diteruskan apa adanya. Untuk LID, digit LID
// tidak pernah ditampilkan sebagai nomor telepon.
func (e *Engine) quotedSenderDisplay(sessionName, participantOrDisplay string) string {
	jid := canonicalParticipantJID(participantOrDisplay)
	if jid == "" {
		return strings.TrimSpace(participantOrDisplay)
	}
	user := jid[:strings.IndexByte(jid, '@')]
	server := jid[strings.IndexByte(jid, '@')+1:]
	if sr, ok := e.getSession(sessionName); ok {
		resolved := strings.TrimSpace(e.resolveChatName(sr, jid, ""))
		if resolved != "" && resolved != jid && !strings.Contains(resolved, "@") &&
			resolved != "+"+user && resolved != formatPhoneFromJID(jid) &&
			!strings.Contains(resolved, user) {
			return resolved
		}
	}
	if server == types.HiddenUserServer || server == types.HostedLIDServer ||
		server == types.BotServer {
		return ""
	}
	return formatPhoneFromJID(jid)
}

func (e *Engine) saveMessage(
	sessionName, msgID, chatID, chatName, fromJID, toJID string,
	fromMe bool,
	em extractedMedia,
	ts int64,
	explicitUnread, archived, pinned, isChan int64,
) {
	senderName := ""
	senderPhone := ""
	if !fromMe && fromJID != "" && fromJID != chatID {
		senderPhone = formatPhoneFromJID(fromJID)
		if sr, ok := e.getSession(sessionName); ok {
			senderName = e.resolveChatName(sr, fromJID, "")
		}
	}
	fromMeInt := 0
	unreadInc := int64(1)
	if fromMe {
		fromMeInt = 1
		unreadInc = 0
	}
	var expiresAt int64
	if em.ephemeralSecs > 0 && ts > 0 {
		expiresAt = ts + em.ephemeralSecs
	}
	quotedSender := e.quotedSenderDisplay(sessionName, em.quotedSender)
	_, _ = e.cacheDB.Exec(`
		INSERT INTO messages (session_name, message_id, chat_id, from_jid, to_jid, from_me, body, msg_type, media_mime, media_filename, media_proto_b64, media_thumb_b64, sender_name, sender_phone, quoted_id, quoted_sender, quoted_body, file_size, duration_s, expires_at, timestamp)
		VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
		ON CONFLICT(session_name, message_id) DO UPDATE SET
			body = excluded.body,
			msg_type = excluded.msg_type,
			media_proto_b64 = CASE WHEN excluded.media_proto_b64 != '' THEN excluded.media_proto_b64 ELSE messages.media_proto_b64 END,
			media_thumb_b64 = CASE WHEN excluded.media_thumb_b64 != '' THEN excluded.media_thumb_b64 ELSE messages.media_thumb_b64 END,
			sender_name = CASE WHEN excluded.sender_name != '' THEN excluded.sender_name ELSE messages.sender_name END,
			sender_phone = CASE WHEN excluded.sender_phone != '' THEN excluded.sender_phone ELSE messages.sender_phone END,
			quoted_id = CASE WHEN excluded.quoted_id != '' THEN excluded.quoted_id ELSE messages.quoted_id END,
			quoted_sender = CASE WHEN excluded.quoted_sender != '' THEN excluded.quoted_sender ELSE messages.quoted_sender END,
			quoted_body = CASE WHEN excluded.quoted_body != '' THEN excluded.quoted_body ELSE messages.quoted_body END,
			file_size = CASE WHEN excluded.file_size > 0 THEN excluded.file_size ELSE messages.file_size END,
			duration_s = CASE WHEN excluded.duration_s > 0 THEN excluded.duration_s ELSE messages.duration_s END,
			expires_at = CASE WHEN excluded.expires_at > 0 THEN excluded.expires_at ELSE messages.expires_at END
	`, sessionName, msgID, chatID, fromJID, toJID, fromMeInt, em.body, em.msgType, em.mime, em.filename, em.protoB64, em.thumbB64, senderName, senderPhone, em.quotedID, quotedSender, em.quotedBody, em.fileSize, em.durationS, expiresAt, ts)

	if chatID == "status@broadcast" {
		return
	}
	if explicitUnread >= 0 {
		archVal := int64(0)
		if archived > 0 {
			archVal = 1
		}
		pinVal := int64(0)
		if pinned > 0 {
			pinVal = 1
		}
		_, _ = e.cacheDB.Exec(`
			INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body, is_archived, is_pinned, is_channel)
			VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
			ON CONFLICT(session_name, chat_id) DO UPDATE SET
				name = CASE WHEN excluded.name != '' AND excluded.name != excluded.chat_id THEN excluded.name ELSE chats.name END,
				unread_count = excluded.unread_count,
				is_archived = excluded.is_archived,
				is_pinned = excluded.is_pinned,
				is_channel = MAX(chats.is_channel, excluded.is_channel),
				last_message_ts = MAX(chats.last_message_ts, excluded.last_message_ts),
				last_message_body = CASE WHEN excluded.last_message_ts >= chats.last_message_ts THEN excluded.last_message_body ELSE chats.last_message_body END
		`, sessionName, chatID, chatName, explicitUnread, ts, em.body, archVal, pinVal, isChan)
	} else {
		_, _ = e.cacheDB.Exec(`
			INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body, is_channel)
			VALUES (?, ?, ?, ?, ?, ?, ?)
			ON CONFLICT(session_name, chat_id) DO UPDATE SET
				name = CASE WHEN chats.name = chats.chat_id AND excluded.name != excluded.chat_id THEN excluded.name ELSE chats.name END,
				unread_count = chats.unread_count + ?,
				is_channel = MAX(chats.is_channel, excluded.is_channel),
				last_message_ts = MAX(chats.last_message_ts, excluded.last_message_ts),
				last_message_body = CASE WHEN excluded.last_message_ts >= chats.last_message_ts THEN excluded.last_message_body ELSE chats.last_message_body END
		`, sessionName, chatID, chatName, unreadInc, ts, em.body, isChan, unreadInc)
	}
}

func extForMime(mime, fallbackName string) string {
	lower := strings.ToLower(mime)
	switch {
	case strings.Contains(lower, "jpeg") || strings.Contains(lower, "jpg"):
		return ".jpg"
	case strings.Contains(lower, "png"):
		return ".png"
	case strings.Contains(lower, "webp"):
		return ".webp"
	case strings.Contains(lower, "mp4"):
		return ".mp4"
	case strings.Contains(lower, "ogg"):
		return ".ogg"
	case strings.Contains(lower, "mpeg") || strings.Contains(lower, "mp3"):
		return ".mp3"
	case strings.Contains(lower, "wav"):
		return ".wav"
	case strings.Contains(lower, "pdf"):
		return ".pdf"
	}
	if ext := filepath.Ext(fallbackName); len(ext) > 1 && len(ext) <= 8 {
		return ext
	}
	return ".bin"
}

func (e *Engine) downloadAndStoreMedia(r *SessionRunner, msgID, msgType, mime, protoB64 string, isStickerLib bool) (string, []byte, error) {
	rawProto, err := base64.StdEncoding.DecodeString(protoB64)
	if err != nil {
		return "", nil, err
	}

	var downloadable whatsmeow.DownloadableMessage
	switch msgType {
	case "image":
		m := &waE2E.ImageMessage{}
		if err := proto.Unmarshal(rawProto, m); err != nil {
			return "", nil, err
		}
		downloadable = m
	case "sticker":
		m := &waE2E.StickerMessage{}
		if err := proto.Unmarshal(rawProto, m); err != nil {
			return "", nil, err
		}
		downloadable = m
	case "video", "gif":
		m := &waE2E.VideoMessage{}
		if err := proto.Unmarshal(rawProto, m); err != nil {
			return "", nil, err
		}
		downloadable = m
	case "document":
		m := &waE2E.DocumentMessage{}
		if err := proto.Unmarshal(rawProto, m); err != nil {
			return "", nil, err
		}
		downloadable = m
	case "audio":
		m := &waE2E.AudioMessage{}
		if err := proto.Unmarshal(rawProto, m); err != nil {
			return "", nil, err
		}
		downloadable = m
	default:
		return "", nil, fmt.Errorf("unsupported media type %s", msgType)
	}

	ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
	defer cancel()
	data, err := r.client.Download(ctx, downloadable)
	if err != nil {
		return "", nil, err
	}
	if len(data) > maxMediaBytes {
		return "", nil, fmt.Errorf("media exceeds 25 MB limit")
	}

	sum := sha256.Sum256(data)
	hashHex := hex.EncodeToString(sum[:])
	ext := extForMime(mime, "")

	var targetDir string
	if isStickerLib || msgType == "sticker" {
		targetDir = filepath.Join(e.mediaDir, "stickers")
	} else {
		targetDir = filepath.Join(e.mediaDir, r.name)
	}
	_ = os.MkdirAll(targetDir, 0o700)
	localPath := filepath.Join(targetDir, hashHex+ext)

	if _, err := os.Stat(localPath); os.IsNotExist(err) {
		if err := os.WriteFile(localPath, data, 0o600); err != nil {
			return "", nil, err
		}
	}

	_, _ = e.cacheDB.Exec(`
		UPDATE messages SET media_local_path = ? WHERE session_name = ? AND message_id = ?
	`, localPath, r.name, msgID)

	if isStickerLib || msgType == "sticker" {
		_, _ = e.cacheDB.Exec(`
			INSERT INTO stickers (sha256, session_name, local_path, mimetype, is_favorite, updated_at)
			VALUES (?, ?, ?, ?, 1, ?)
			ON CONFLICT(sha256) DO UPDATE SET updated_at = excluded.updated_at
		`, hashHex, r.name, localPath, mime, time.Now().Unix())
	}

	return localPath, data, nil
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
	switch r.Method {
	case http.MethodGet:
		e.mu.RLock()
		out := make([]map[string]any, 0, len(e.sessions))
		for _, sr := range e.sessions {
			sr.mu.RLock()
			status := sr.status
			sr.mu.RUnlock()
			var me any = nil
			if sr.client.Store.ID != nil {
				me = map[string]any{
					"id":       sr.client.Store.ID.ToNonAD().String(),
					"pushName": sr.client.Store.PushName,
				}
			}
			out = append(out, map[string]any{
				"name":   sr.name,
				"status": status,
				"engine": map[string]string{"engine": "EMBEDDED-WHATSMEOW"},
				"me":     me,
			})
		}
		e.mu.RUnlock()
		writeJSON(w, http.StatusOK, out)

	case http.MethodPost:
		var req struct {
			Name string `json:"name"`
		}
		if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 64<<10)).Decode(&req); err != nil {
			writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid json"})
			return
		}
		name := strings.TrimSpace(req.Name)
		if !sessionNameRe.MatchString(name) {
			writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid session name"})
			return
		}
		sr, err := e.ensureSession(context.Background(), name)
		if err != nil {
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": err.Error()})
			return
		}
		writeJSON(w, http.StatusCreated, map[string]string{"name": sr.name, "status": "STARTING"})

	default:
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
	}
}

func (e *Engine) handleSessionActions(w http.ResponseWriter, r *http.Request) {
	rest := strings.TrimPrefix(r.URL.Path, "/api/sessions/")
	parts := strings.Split(strings.Trim(rest, "/"), "/")
	if len(parts) < 1 || parts[0] == "" {
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "not found"})
		return
	}
	sessName := parts[0]
	sr, ok := e.getSession(sessName)
	if !ok {
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "session not found"})
		return
	}

	if r.Method == http.MethodDelete && len(parts) == 1 {
		if sr.client.IsLoggedIn() {
			_ = sr.client.Logout(context.Background())
		}
		if sr.cancel != nil {
			sr.cancel()
		}
		sr.client.Disconnect()
		e.mu.Lock()
		delete(e.sessions, sessName)
		e.mu.Unlock()
		_ = os.Remove(sr.dbPath)
		writeJSON(w, http.StatusOK, map[string]string{"status": "deleted"})
		return
	}

	if len(parts) == 2 && r.Method == http.MethodPost {
		switch parts[1] {
		case "start":
			if !sr.client.IsConnected() {
				go e.startSessionWhatsApp(context.Background(), sr)
			}
			writeJSON(w, http.StatusOK, map[string]string{"status": "starting"})
			return
		case "logout":
			if sr.client.IsLoggedIn() {
				_ = sr.client.Logout(context.Background())
			}
			sr.client.Disconnect()
			e.setSessionStatus(sr, "STOPPED")
			writeJSON(w, http.StatusOK, map[string]string{"status": "logged_out"})
			return
		}
	}
	writeJSON(w, http.StatusNotFound, map[string]string{"error": "unknown session action"})
}

func (e *Engine) handleServeSticker(w http.ResponseWriter, r *http.Request) {
	hash := strings.TrimPrefix(r.URL.Path, "/api/stickers/")
	if len(hash) != 64 {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid sticker hash"})
		return
	}
	var localPath, mime string
	err := e.cacheDB.QueryRow(`SELECT local_path, mimetype FROM stickers WHERE sha256 = ?`, hash).Scan(&localPath, &mime)
	if err != nil {
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "sticker not found"})
		return
	}
	data, err := os.ReadFile(localPath)
	if err != nil {
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "sticker file missing"})
		return
	}
	if mime == "" {
		mime = "image/webp"
	}
	w.Header().Set("Content-Type", mime)
	w.WriteHeader(http.StatusOK)
	_, _ = w.Write(data)
}

func (e *Engine) handleSessionScopedRoutes(w http.ResponseWriter, r *http.Request) {
	rest := strings.TrimPrefix(r.URL.Path, "/api/")
	slash := strings.IndexByte(rest, '/')
	if slash <= 0 {
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "endpoint not found"})
		return
	}
	sessName := rest[:slash]
	sub := rest[slash+1:]

	sr, ok := e.getSession(sessName)
	if !ok {
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "session not found"})
		return
	}

	switch {
	case sub == "communities":
		e.handleCommunities(w, r, sr)

	case strings.HasPrefix(sub, "groups/") && strings.HasSuffix(sub, "/info"):
		groupJID := strings.TrimSuffix(strings.TrimPrefix(sub, "groups/"), "/info")
		e.handleGroupInfo(w, r, sr, groupJID)

	case strings.HasPrefix(sub, "groups/") && strings.HasSuffix(sub, "/leave"):
		groupJID := strings.TrimSuffix(strings.TrimPrefix(sub, "groups/"), "/leave")
		e.handleLeaveGroup(w, r, sr, groupJID)

	case strings.HasPrefix(sub, "chats/") && strings.HasSuffix(sub, "/state"):
		chatJID := strings.TrimSuffix(strings.TrimPrefix(sub, "chats/"), "/state")
		e.handleChatState(w, r, sr, chatJID)

	case sub == "statuses" && r.Method == http.MethodPost:
		e.handlePostStatus(w, r, sr)

	case sub == "statuses":
		rows, err := e.cacheDB.Query(`
			SELECT message_id, from_jid, body, msg_type, media_local_path, timestamp, COALESCE(sender_name, '')
			FROM messages
			WHERE session_name = ? AND chat_id = 'status@broadcast'
			ORDER BY timestamp DESC
			LIMIT 100`, sessName)
		if err != nil {
			writeJSON(w, http.StatusOK, []any{})
			return
		}
		defer rows.Close()
		out := make([]map[string]any, 0)
		for rows.Next() {
			var id, fromJID, body, msgType, mediaPath, senderName string
			var ts int64
			if err := rows.Scan(&id, &fromJID, &body, &msgType, &mediaPath, &ts, &senderName); err != nil {
				continue
			}
			if senderName == "" && fromJID != "" {
				senderName = e.resolveChatName(sr, fromJID, "")
			}
			if senderName == "" {
				senderName = formatPhoneFromJID(fromJID)
			}
			out = append(out, map[string]any{
				"id":         id,
				"senderJid":  fromJID,
				"senderName": senderName,
				"body":       body,
				"msgType":    msgType,
				"mediaPath":  mediaPath,
				"timestamp":  ts,
			})
		}
		writeJSON(w, http.StatusOK, out)

	case sub == "auth/qr":
		sr.mu.RLock()
		qr := sr.latestQR
		sr.mu.RUnlock()
		if qr == "" {
			writeJSON(w, http.StatusNotFound, map[string]string{"error": "QR belum tersedia"})
			return
		}
		writeJSON(w, http.StatusOK, map[string]string{"value": qr})

	case strings.HasPrefix(sub, "avatar/"):
		chatID := strings.TrimPrefix(sub, "avatar/")
		sum := sha256.Sum256([]byte(sessName + ":" + chatID))
		avatarPath := filepath.Join(e.mediaDir, "avatars", hex.EncodeToString(sum[:])+".jpg")

		if b, err := os.ReadFile(avatarPath); err == nil && len(b) > 0 {
			w.Header().Set("Content-Type", "image/jpeg")
			w.WriteHeader(http.StatusOK)
			_, _ = w.Write(b)
			return
		}

		jid, err := types.ParseJID(chatID)
		if err != nil {
			writeJSON(w, http.StatusNotFound, map[string]string{"error": "invalid jid"})
			return
		}
		ctx, cancel := context.WithTimeout(r.Context(), 8*time.Second)
		defer cancel()
		info, err := sr.client.GetProfilePictureInfo(ctx, jid, &whatsmeow.GetProfilePictureParams{Preview: true})
		if err != nil || info == nil || info.URL == "" {
			writeJSON(w, http.StatusNotFound, map[string]string{"error": "no avatar"})
			return
		}
		resp, err := http.Get(info.URL)
		if err != nil || resp.StatusCode != http.StatusOK {
			if resp != nil {
				resp.Body.Close()
			}
			writeJSON(w, http.StatusNotFound, map[string]string{"error": "avatar fetch failed"})
			return
		}
		defer resp.Body.Close()
		imgBytes, err := io.ReadAll(io.LimitReader(resp.Body, 2*1024*1024))
		if err != nil || len(imgBytes) == 0 {
			writeJSON(w, http.StatusNotFound, map[string]string{"error": "empty avatar"})
			return
		}
		_ = os.WriteFile(avatarPath, imgBytes, 0o600)
		w.Header().Set("Content-Type", "image/jpeg")
		w.WriteHeader(http.StatusOK)
		_, _ = w.Write(imgBytes)

	case sub == "stickers":
		rows, err := e.cacheDB.Query(`
			SELECT sha256, local_path, mimetype, is_favorite
			FROM stickers ORDER BY updated_at DESC LIMIT 60
		`)
		if err != nil {
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": err.Error()})
			return
		}
		defer rows.Close()
		out := make([]map[string]any, 0)
		for rows.Next() {
			var hash, lp, mime string
			var fav int
			if rows.Scan(&hash, &lp, &mime, &fav) == nil {
				out = append(out, map[string]any{
					"sha256":     hash,
					"localPath":  lp,
					"mimetype":   mime,
					"isFavorite": fav != 0,
				})
			}
		}
		writeJSON(w, http.StatusOK, out)

	case strings.HasPrefix(sub, "media/"):
		msgID := strings.TrimPrefix(sub, "media/")
		wantThumb := r.URL.Query().Get("thumb") == "1"
		var msgType, mime, fname, localPath, protoB64, thumbB64 string
		err := e.cacheDB.QueryRow(`
			SELECT msg_type, media_mime, media_filename, media_local_path, media_proto_b64, media_thumb_b64
			FROM messages WHERE session_name = ? AND message_id = ?
		`, sessName, msgID).Scan(&msgType, &mime, &fname, &localPath, &protoB64, &thumbB64)
		if err != nil {
			writeJSON(w, http.StatusNotFound, map[string]string{"error": "media metadata not found"})
			return
		}

		// Fast path for video/GIF inline preview thumbnail
		if wantThumb && thumbB64 != "" {
			if tb, decErr := base64.StdEncoding.DecodeString(thumbB64); decErr == nil && len(tb) > 0 {
				w.Header().Set("Content-Type", "image/jpeg")
				w.WriteHeader(http.StatusOK)
				_, _ = w.Write(tb)
				return
			}
		}

		var data []byte
		if localPath != "" {
			if b, rerr := os.ReadFile(localPath); rerr == nil {
				data = b
			}
		}
		if len(data) == 0 {
			if protoB64 == "" {
				// Fallback to inline thumbnail if full media proto is unavailable
				if thumbB64 != "" {
					if tb, decErr := base64.StdEncoding.DecodeString(thumbB64); decErr == nil && len(tb) > 0 {
						w.Header().Set("Content-Type", "image/jpeg")
						w.WriteHeader(http.StatusOK)
						_, _ = w.Write(tb)
						return
					}
				}
				writeJSON(w, http.StatusNotFound, map[string]string{"error": "media payload unavailable"})
				return
			}
			lp, b, derr := e.downloadAndStoreMedia(sr, msgID, msgType, mime, protoB64, msgType == "sticker")
			if derr != nil {
				if thumbB64 != "" {
					if tb, decErr := base64.StdEncoding.DecodeString(thumbB64); decErr == nil && len(tb) > 0 {
						w.Header().Set("Content-Type", "image/jpeg")
						w.WriteHeader(http.StatusOK)
						_, _ = w.Write(tb)
						return
					}
				}
				writeJSON(w, http.StatusBadGateway, map[string]string{"error": derr.Error()})
				return
			}
			localPath = lp
			data = b
		}
		if mime == "" {
			mime = "application/octet-stream"
		}
		w.Header().Set("Content-Type", mime)
		w.Header().Set("X-Media-Local-Path", localPath)
		if fname != "" {
			w.Header().Set("X-Media-Filename", fname)
		}
		w.WriteHeader(http.StatusOK)
		_, _ = w.Write(data)

	case sub == "chats/overview":
		limit := parseBoundedInt(r.URL.Query().Get("limit"), 150, 1, 200)
		offset := parseBoundedInt(r.URL.Query().Get("offset"), 0, 0, 100000)
		rows, err := e.cacheDB.Query(`
			SELECT chat_id, name, unread_count, last_message_ts, last_message_body, is_archived, is_pinned, is_channel
			FROM chats WHERE session_name = ?
			ORDER BY is_pinned DESC, last_message_ts DESC LIMIT ? OFFSET ?
		`, sessName, limit, offset)
		if err != nil {
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": err.Error()})
			return
		}
		defer rows.Close()
		out := make([]map[string]any, 0)
		for rows.Next() {
			var id, name, body string
			var unread, ts, archived, pinned, isChan int64
			if err := rows.Scan(&id, &name, &unread, &ts, &body, &archived, &pinned, &isChan); err == nil {
				resolvedName := e.resolveChatName(sr, id, name)
				out = append(out, map[string]any{
					"id":          id,
					"name":        resolvedName,
					"unreadCount": unread,
					"archived":    archived != 0,
					"pinned":      pinned != 0,
					"isChannel":   isChan != 0 || strings.HasSuffix(id, "@newsletter"),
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
			SELECT message_id, from_jid, to_jid, from_me, body, msg_type, media_local_path, media_filename, media_mime, sender_name, sender_phone, quoted_id, quoted_sender, quoted_body, reaction, COALESCE(ack, 1), COALESCE(file_size, 0), COALESCE(duration_s, 0), COALESCE(expires_at, 0), timestamp
			FROM messages
			WHERE session_name = ? AND chat_id = ? AND timestamp >= ?
			ORDER BY timestamp DESC LIMIT ?
		`, sessName, chatID, sinceTS, limit)
		if err != nil {
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": err.Error()})
			return
		}
		defer rows.Close()
		out := make([]map[string]any, 0)
		for rows.Next() {
			var id, from, to, body, mtype, localPath, fname, mime, sName, sPhone, qID, qSender, qBody, react string
			var fromMe int
			var ack, fsize, durS, expAt, ts int64
			if err := rows.Scan(&id, &from, &to, &fromMe, &body, &mtype, &localPath, &fname, &mime, &sName, &sPhone, &qID, &qSender, &qBody, &react, &ack, &fsize, &durS, &expAt, &ts); err == nil {
				out = append(out, map[string]any{
					"id":           id,
					"from":         chatID,
					"to":           chatID,
					"senderJid":    from,
					"senderName":   sName,
					"senderPhone":  sPhone,
					"quotedId":     qID,
					"quotedSender": qSender,
					"quotedBody":   qBody,
					"reaction":     react,
					"fromMe":       fromMe != 0,
					"body":         body,
					"timestamp":    ts,
					"ack":          ack,
					"type":         mtype,
					"mediaRef":     localPath,
					"fileName":     fname,
					"fileSize":     fsize,
					"mimeType":     mime,
					"durationS":    durS,
					"expiresAt":    expAt,
				})
			}
		}
		writeJSON(w, http.StatusOK, out)

	default:
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "endpoint not found"})
	}
}

// replyQuoteRequest adalah bagian kutipan dari permintaan kirim teks.
type replyQuoteRequest struct {
	ID         string
	Sender     string // participant JID (bukan nama tampilan)
	SenderName string // nama tampilan, hanya untuk label kutipan lokal
	Body       string // pratinjau tampilan
	Type       string
	Caption    string
	FileName   string
	MimeType   string
	DurationS  int64
}

type cachedQuotedMessage struct {
	msgType  string
	body     string
	protoB64 string
	mime     string
	filename string
	fromJID  string
	fromMe   bool
}

// lookupCachedQuoted mencari pesan asli di cache engine (proto media +
// pengirim sebenarnya) berdasarkan stanza id.
func (e *Engine) lookupCachedQuoted(sessionName, chatID, msgID string) *cachedQuotedMessage {
	if e.cacheDB == nil || msgID == "" {
		return nil
	}
	var c cachedQuotedMessage
	var fromMe int
	err := e.cacheDB.QueryRow(`
		SELECT msg_type, body, media_proto_b64, media_mime, media_filename, from_jid, from_me
		FROM messages
		WHERE session_name = ? AND message_id = ? AND chat_id = ?
	`, sessionName, msgID, chatID).Scan(
		&c.msgType, &c.body, &c.protoB64, &c.mime, &c.filename, &c.fromJID, &fromMe)
	if err != nil {
		err = e.cacheDB.QueryRow(`
			SELECT msg_type, body, media_proto_b64, media_mime, media_filename, from_jid, from_me
			FROM messages
			WHERE session_name = ? AND message_id = ?
		`, sessionName, msgID).Scan(
			&c.msgType, &c.body, &c.protoB64, &c.mime, &c.filename, &c.fromJID, &fromMe)
		if err != nil {
			return nil
		}
	}
	c.fromMe = fromMe != 0
	return &c
}

// quotedMessageFromProto membangun ulang QuotedMessage dari proto sub-pesan
// yang tersimpan di cache (thumbnail/caption/media key asli ikut), tanpa
// ContextInfo bersarang.
func quotedMessageFromProto(msgType, protoB64 string) *waE2E.Message {
	if protoB64 == "" {
		return nil
	}
	raw, err := base64.StdEncoding.DecodeString(protoB64)
	if err != nil || len(raw) == 0 {
		return nil
	}
	switch msgType {
	case "image":
		m := &waE2E.ImageMessage{}
		if proto.Unmarshal(raw, m) == nil {
			m.ContextInfo = nil
			return &waE2E.Message{ImageMessage: m}
		}
	case "video", "gif":
		m := &waE2E.VideoMessage{}
		if proto.Unmarshal(raw, m) == nil {
			m.ContextInfo = nil
			if msgType == "gif" {
				m.GifPlayback = proto.Bool(true)
			}
			return &waE2E.Message{VideoMessage: m}
		}
	case "sticker":
		m := &waE2E.StickerMessage{}
		if proto.Unmarshal(raw, m) == nil {
			m.ContextInfo = nil
			return &waE2E.Message{StickerMessage: m}
		}
	case "document":
		m := &waE2E.DocumentMessage{}
		if proto.Unmarshal(raw, m) == nil {
			m.ContextInfo = nil
			return &waE2E.Message{DocumentMessage: m}
		}
	case "audio", "voice":
		m := &waE2E.AudioMessage{}
		if proto.Unmarshal(raw, m) == nil {
			m.ContextInfo = nil
			return &waE2E.Message{AudioMessage: m}
		}
	case "location":
		m := &waE2E.LocationMessage{}
		if proto.Unmarshal(raw, m) == nil {
			m.ContextInfo = nil
			return &waE2E.Message{LocationMessage: m}
		}
	case "contact":
		m := &waE2E.ContactMessage{}
		if proto.Unmarshal(raw, m) == nil {
			m.ContextInfo = nil
			return &waE2E.Message{ContactMessage: m}
		}
	}
	return nil
}

func stripQuotePlaceholder(body string, labels ...string) string {
	body = strings.TrimSpace(body)
	for _, label := range labels {
		if body == label {
			return ""
		}
		if strings.HasPrefix(body, label+" ") {
			return strings.TrimSpace(strings.TrimPrefix(body, label))
		}
	}
	return body
}

// synthesizeQuotedMessage membangun QuotedMessage sesuai tipe dari data
// permintaan bila proto asli tidak ada di cache (mis. pesan lama).
func synthesizeQuotedMessage(req replyQuoteRequest) *waE2E.Message {
	caption := strings.TrimSpace(req.Caption)
	switch req.Type {
	case "image":
		if caption == "" {
			caption = stripQuotePlaceholder(req.Body, "[Foto]", "[Gambar]")
		}
		mime := req.MimeType
		if mime == "" {
			mime = "image/jpeg"
		}
		return &waE2E.Message{ImageMessage: &waE2E.ImageMessage{
			Caption:  proto.String(caption),
			Mimetype: proto.String(mime),
		}}
	case "video", "gif":
		if caption == "" {
			caption = stripQuotePlaceholder(req.Body, "[Video]", "[GIF]")
		}
		mime := req.MimeType
		if mime == "" {
			mime = "video/mp4"
		}
		return &waE2E.Message{VideoMessage: &waE2E.VideoMessage{
			Caption:     proto.String(caption),
			Mimetype:    proto.String(mime),
			Seconds:     proto.Uint32(uint32(max(req.DurationS, 0))),
			GifPlayback: proto.Bool(req.Type == "gif"),
		}}
	case "sticker":
		mime := req.MimeType
		if mime == "" {
			mime = "image/webp"
		}
		return &waE2E.Message{StickerMessage: &waE2E.StickerMessage{
			Mimetype: proto.String(mime),
		}}
	case "document":
		fname := strings.TrimSpace(req.FileName)
		if fname == "" {
			fname = stripQuotePlaceholder(req.Body, "[Dokumen]")
		}
		if fname == "" {
			fname = "dokumen"
		}
		mime := req.MimeType
		if mime == "" {
			mime = "application/octet-stream"
		}
		return &waE2E.Message{DocumentMessage: &waE2E.DocumentMessage{
			FileName: proto.String(fname),
			Title:    proto.String(fname),
			Mimetype: proto.String(mime),
			Caption:  proto.String(caption),
		}}
	case "audio", "voice":
		mime := req.MimeType
		if mime == "" {
			mime = "audio/ogg; codecs=opus"
		}
		return &waE2E.Message{AudioMessage: &waE2E.AudioMessage{
			Mimetype: proto.String(mime),
			Seconds:  proto.Uint32(uint32(max(req.DurationS, 0))),
			PTT:      proto.Bool(req.Body != "[Audio]"),
		}}
	case "location":
		name := caption
		if name == "" {
			name = stripQuotePlaceholder(req.Body, "[Lokasi]")
		}
		return &waE2E.Message{LocationMessage: &waE2E.LocationMessage{
			Name:    proto.String(name),
			Address: proto.String(name),
		}}
	case "contact":
		name := stripQuotePlaceholder(req.Body, "[Kontak]")
		return &waE2E.Message{ContactMessage: &waE2E.ContactMessage{
			DisplayName: proto.String(name),
		}}
	default:
		return &waE2E.Message{Conversation: proto.String(req.Body)}
	}
}

// buildQuotedMessage memilih proto asli dari cache bila tersedia, selain itu
// sintesis sesuai tipe. Tipe cache menang atas tipe permintaan.
func buildQuotedMessage(req replyQuoteRequest, cached *cachedQuotedMessage) *waE2E.Message {
	if cached != nil {
		if qm := quotedMessageFromProto(cached.msgType, cached.protoB64); qm != nil {
			return qm
		}
		if req.Type == "" {
			req.Type = cached.msgType
		}
		if req.Body == "" {
			req.Body = cached.body
		}
		if req.FileName == "" {
			req.FileName = cached.filename
		}
		if req.MimeType == "" {
			req.MimeType = cached.mime
		}
	}
	return synthesizeQuotedMessage(req)
}

// resolveReplyParticipant menentukan Participant kutipan: JID dari klien
// (tervalidasi), lalu pengirim asli di cache, lalu lawan DM. Nama tampilan
// tidak pernah lolos; grup tanpa identitas -> "" (dikosongkan, bukan salah).
func resolveReplyParticipant(reqSender string, cached *cachedQuotedMessage, chatJID types.JID, ownJID string) string {
	if jid := canonicalParticipantJID(reqSender); jid != "" {
		return jid
	}
	if cached != nil {
		if cached.fromMe {
			if jid := canonicalParticipantJID(ownJID); jid != "" {
				return jid
			}
		} else if jid := canonicalParticipantJID(cached.fromJID); jid != "" {
			return jid
		}
	}
	return canonicalParticipantJID(chatJID.ToNonAD().String())
}

// buildReplyContextInfo merakit ContextInfo balas yang benar:
// StanzaID + Participant (JID sesuai addressing) + QuotedMessage bertipe +
// RemoteJID chat tujuan.
func buildReplyContextInfo(req replyQuoteRequest, cached *cachedQuotedMessage, chatJID types.JID, ownJID string) *waE2E.ContextInfo {
	ci := &waE2E.ContextInfo{
		StanzaID:      proto.String(req.ID),
		QuotedMessage: buildQuotedMessage(req, cached),
		RemoteJID:     proto.String(chatJID.ToNonAD().String()),
	}
	if participant := resolveReplyParticipant(req.Sender, cached, chatJID, ownJID); participant != "" {
		ci.Participant = proto.String(participant)
	}
	return ci
}

func (e *Engine) handleSendText(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return
	}
	var req struct {
		Session           string `json:"session"`
		ChatID            string `json:"chatId"`
		Text              string `json:"text"`
		ReplyToID         string `json:"replyToId"`
		ReplyToSender     string `json:"replyToSender"`
		ReplyToSenderName string `json:"replyToSenderName"`
		ReplyToBody       string `json:"replyToBody"`
		ReplyToType       string `json:"replyToType"`
		ReplyToCaption    string `json:"replyToCaption"`
		ReplyToFileName   string `json:"replyToFileName"`
		ReplyToMimeType   string `json:"replyToMimeType"`
		ReplyToDurationS  int64  `json:"replyToDurationS"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(&req); err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid json"})
		return
	}
	if req.Session == "" {
		req.Session = "default"
	}
	sr, ok := e.getSession(req.Session)
	if !ok {
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "session not found"})
		return
	}
	jid, err := parseTargetJID(req.ChatID)
	if err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": err.Error()})
		return
	}
	chatStr := jid.ToNonAD().String()
	ownJID := ""
	if sr.client != nil && sr.client.Store.ID != nil {
		ownJID = sr.client.Store.ID.ToNonAD().String()
	}
	var outMsg *waE2E.Message
	var quoteReq replyQuoteRequest
	var cached *cachedQuotedMessage
	if req.ReplyToID != "" {
		quoteReq = replyQuoteRequest{
			ID:         req.ReplyToID,
			Sender:     req.ReplyToSender,
			SenderName: req.ReplyToSenderName,
			Body:       req.ReplyToBody,
			Type:       req.ReplyToType,
			Caption:    req.ReplyToCaption,
			FileName:   req.ReplyToFileName,
			MimeType:   req.ReplyToMimeType,
			DurationS:  req.ReplyToDurationS,
		}
		cached = e.lookupCachedQuoted(sr.name, chatStr, req.ReplyToID)
		outMsg = &waE2E.Message{
			ExtendedTextMessage: &waE2E.ExtendedTextMessage{
				Text:        proto.String(req.Text),
				ContextInfo: buildReplyContextInfo(quoteReq, cached, jid, ownJID),
			},
		}
	} else {
		outMsg = &waE2E.Message{
			Conversation: proto.String(req.Text),
		}
	}
	resp, err := sr.client.SendMessage(r.Context(), jid, outMsg)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": err.Error()})
		return
	}
	name := e.resolveChatName(sr, chatStr, "")
	fromJID := ownJID
	if fromJID == "" {
		fromJID = chatStr
	}
	sent := extractedMedia{msgType: "text", body: req.Text}
	if req.ReplyToID != "" {
		// Simpan kutipan bersama pesan terkirim agar bubble sendiri tetap
		// berkutip setelah reload (sebelumnya quote hilang di engine).
		sent.quotedID = req.ReplyToID
		sent.quotedSender = quoteReq.SenderName
		if sent.quotedSender == "" {
			sent.quotedSender = resolveReplyParticipant(quoteReq.Sender, cached, jid, ownJID)
		}
		sent.quotedBody = quoteReq.Body
		if sent.quotedBody == "" {
			sent.quotedBody = quotedPreview(buildQuotedMessage(quoteReq, cached))
		}
	}
	e.saveMessage(sr.name, resp.ID, chatStr, name, fromJID, chatStr, true, sent, resp.Timestamp.Unix(), -1, -1, -1, 0)
	writeJSON(w, http.StatusOK, map[string]string{"id": resp.ID})
}

func (e *Engine) handleSendMedia(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return
	}
	var req struct {
		Session    string `json:"session"`
		ChatID     string `json:"chatId"`
		Kind       string `json:"kind"` // image | video | document | sticker | voice
		Filename   string `json:"filename"`
		Mimetype   string `json:"mimetype"`
		DataBase64 string `json:"dataBase64"`
		Caption    string `json:"caption"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 36*1024*1024)).Decode(&req); err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid media payload"})
		return
	}
	if req.Session == "" {
		req.Session = "default"
	}
	sr, ok := e.getSession(req.Session)
	if !ok {
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "session not found"})
		return
	}
	rawBytes, err := base64.StdEncoding.DecodeString(req.DataBase64)
	if err != nil || len(rawBytes) == 0 || len(rawBytes) > maxMediaBytes {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid or oversized media (>25MB)"})
		return
	}
	jid, err := parseTargetJID(req.ChatID)
	if err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": err.Error()})
		return
	}

	var waMediaType whatsmeow.MediaType
	switch req.Kind {
	case "image", "sticker":
		waMediaType = whatsmeow.MediaImage
	case "video", "gif":
		waMediaType = whatsmeow.MediaVideo
	case "voice", "audio":
		waMediaType = whatsmeow.MediaAudio
	default:
		waMediaType = whatsmeow.MediaDocument
	}

	uploaded, err := sr.client.Upload(r.Context(), rawBytes, waMediaType)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": "upload failed: " + err.Error()})
		return
	}

	mime := req.Mimetype
	if mime == "" {
		mime = http.DetectContentType(rawBytes)
	}
	var waMsg *waE2E.Message
	var body string
	var msgType string

	switch req.Kind {
	case "image":
		msgType = "image"
		body = "[Foto]"
		if req.Caption != "" {
			body = req.Caption
		}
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
	case "video", "gif":
		msgType = req.Kind
		body = "[Video]"
		if req.Kind == "gif" {
			body = "[GIF]"
		}
		waMsg = &waE2E.Message{
			VideoMessage: &waE2E.VideoMessage{
				URL:           proto.String(uploaded.URL),
				DirectPath:    proto.String(uploaded.DirectPath),
				MediaKey:      uploaded.MediaKey,
				Mimetype:      proto.String(mime),
				Caption:       proto.String(req.Caption),
				GifPlayback:   proto.Bool(req.Kind == "gif"),
				FileEncSHA256: uploaded.FileEncSHA256,
				FileSHA256:    uploaded.FileSHA256,
				FileLength:    proto.Uint64(uint64(len(rawBytes))),
			},
		}
	case "sticker":
		msgType = "sticker"
		body = "[Stiker]"
		waMsg = &waE2E.Message{
			StickerMessage: &waE2E.StickerMessage{
				URL:           proto.String(uploaded.URL),
				DirectPath:    proto.String(uploaded.DirectPath),
				MediaKey:      uploaded.MediaKey,
				Mimetype:      proto.String("image/webp"),
				FileEncSHA256: uploaded.FileEncSHA256,
				FileSHA256:    uploaded.FileSHA256,
				FileLength:    proto.Uint64(uint64(len(rawBytes))),
			},
		}
	case "voice", "audio":
		msgType = "audio"
		body = "[Voice Note]"
		waMsg = &waE2E.Message{
			AudioMessage: &waE2E.AudioMessage{
				URL:           proto.String(uploaded.URL),
				DirectPath:    proto.String(uploaded.DirectPath),
				MediaKey:      uploaded.MediaKey,
				Mimetype:      proto.String(mime),
				PTT:           proto.Bool(req.Kind == "voice"),
				FileEncSHA256: uploaded.FileEncSHA256,
				FileSHA256:    uploaded.FileSHA256,
				FileLength:    proto.Uint64(uint64(len(rawBytes))),
			},
		}
	default:
		msgType = "document"
		fname := req.Filename
		if fname == "" {
			fname = "file"
		}
		body = fname
		waMsg = &waE2E.Message{
			DocumentMessage: &waE2E.DocumentMessage{
				URL:           proto.String(uploaded.URL),
				DirectPath:    proto.String(uploaded.DirectPath),
				MediaKey:      uploaded.MediaKey,
				Mimetype:      proto.String(mime),
				FileName:      proto.String(fname),
				Title:         proto.String(fname),
				FileEncSHA256: uploaded.FileEncSHA256,
				FileSHA256:    uploaded.FileSHA256,
				FileLength:    proto.Uint64(uint64(len(rawBytes))),
			},
		}
	}

	resp, err := sr.client.SendMessage(r.Context(), jid, waMsg)
	if err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": err.Error()})
		return
	}

	sum := sha256.Sum256(rawBytes)
	hashHex := hex.EncodeToString(sum[:])
	ext := extForMime(mime, req.Filename)
	dir := filepath.Join(e.mediaDir, sr.name)
	if msgType == "sticker" {
		dir = filepath.Join(e.mediaDir, "stickers")
	}
	_ = os.MkdirAll(dir, 0o700)
	localPath := filepath.Join(dir, hashHex+ext)
	_ = os.WriteFile(localPath, rawBytes, 0o600)

	chatStr := jid.ToNonAD().String()
	name := e.resolveChatName(sr, chatStr, "")
	e.saveMessage(sr.name, resp.ID, chatStr, name, chatStr, chatStr, true, extractedMedia{
		msgType:  msgType,
		body:     body,
		mime:     mime,
		filename: req.Filename,
	}, resp.Timestamp.Unix(), -1, -1, -1, 0)
	_, _ = e.cacheDB.Exec(`UPDATE messages SET media_local_path = ? WHERE session_name = ? AND message_id = ?`, localPath, sr.name, resp.ID)

	if msgType == "sticker" {
		_, _ = e.cacheDB.Exec(`
			INSERT INTO stickers (sha256, session_name, local_path, mimetype, is_favorite, updated_at)
			VALUES (?, ?, ?, ?, 1, ?)
			ON CONFLICT(sha256) DO UPDATE SET updated_at = excluded.updated_at
		`, hashHex, sr.name, localPath, mime, time.Now().Unix())
	}

	writeJSON(w, http.StatusOK, map[string]string{"id": resp.ID, "mediaRef": localPath})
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

func (e *Engine) handleReact(w http.ResponseWriter, r *http.Request) {
	if r.Method != http.MethodPost {
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return
	}
	var req struct {
		Session   string `json:"session"`
		ChatID    string `json:"chatId"`
		MessageID string `json:"messageId"`
		SenderJID string `json:"senderJid"`
		Emoji     string `json:"emoji"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 64<<10)).Decode(&req); err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "invalid json"})
		return
	}
	if req.Session == "" {
		req.Session = "default"
	}
	sr, ok := e.getSession(req.Session)
	if !ok {
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "session not found"})
		return
	}
	chatJID, err := parseTargetJID(req.ChatID)
	if err != nil {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": err.Error()})
		return
	}
	senderJID := types.EmptyJID
	if req.SenderJID != "" {
		if parsed, perr := parseTargetJID(req.SenderJID); perr == nil {
			senderJID = parsed
		}
	}
	reactMsg := sr.client.BuildReaction(chatJID, senderJID, req.MessageID, req.Emoji)
	if _, err := sr.client.SendMessage(r.Context(), chatJID, reactMsg); err != nil {
		writeJSON(w, http.StatusBadGateway, map[string]string{"error": err.Error()})
		return
	}
	_, _ = e.cacheDB.Exec(`UPDATE messages SET reaction = ? WHERE session_name = ? AND message_id = ?`, req.Emoji, sr.name, req.MessageID)
	writeJSON(w, http.StatusOK, map[string]string{"status": "ok"})
}
