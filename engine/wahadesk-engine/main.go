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
	"go.mau.fi/whatsmeow/appstate"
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
	name      string
	mu        sync.RWMutex
	status    string
	latestQR  string
	qrFirstAt time.Time
	client    *whatsmeow.Client
	dbPath    string
	cancel    context.CancelFunc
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

	// Sticker sync (issue 5). Nil in production; tests inject fakes.
	stickerDownload   func(ctx context.Context, r *SessionRunner, msg whatsmeow.DownloadableMessage) ([]byte, error)
	fetchStickerPack  func(ctx context.Context, r *SessionRunner, packID string) (*types.StickerPack, error)
	stickerRefreshMu  sync.Mutex
	stickerRefreshing map[string]bool
	// Pairing code: nil di produksi (whatsmeow PairPhone); test
	// menyuntikkan fake agar tidak pernah pairing akun asli.
	pairPhone func(ctx context.Context, r *SessionRunner, phone string) (string, error)

	// Grup/admin/blokir (groups_admin.go). Nil in production; tests
	// inject fakes agar tidak ada aksi live ke akun asli.
	groupAdminOverride func(sr *SessionRunner) groupAdminClient
	ownJIDsOverride    func(sr *SessionRunner) []string

	// Jahitan uji operasi pesan. Nil di produksi.
	msgOpsSend     func(ctx context.Context, r *SessionRunner, chat types.JID, msg *waE2E.Message) (string, int64, error)
	msgOpsAppState func(ctx context.Context, r *SessionRunner, patch appstate.PatchInfo) error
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
			muted_until INTEGER NOT NULL DEFAULT 0,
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
		CREATE INDEX IF NOT EXISTS idx_messages_sess_chat_ts_id ON messages(session_name, chat_id, timestamp DESC, message_id DESC);
		CREATE INDEX IF NOT EXISTS idx_chats_sess_pinned_ts ON chats(session_name, is_pinned DESC, last_message_ts DESC, chat_id ASC);

		CREATE TABLE IF NOT EXISTS stickers (
			sha256 TEXT PRIMARY KEY NOT NULL,
			session_name TEXT NOT NULL,
			local_path TEXT NOT NULL,
			mimetype TEXT NOT NULL DEFAULT 'image/webp',
			is_favorite INTEGER NOT NULL DEFAULT 0,
			updated_at INTEGER NOT NULL DEFAULT 0
		);
		CREATE TABLE IF NOT EXISTS lid_mappings (
			session_name TEXT NOT NULL,
			lid_jid TEXT NOT NULL,
			pn_jid TEXT NOT NULL,
			updated_at INTEGER NOT NULL DEFAULT 0,
			PRIMARY KEY (session_name, lid_jid)
		);
		CREATE INDEX IF NOT EXISTS idx_lid_mappings_pn ON lid_mappings(session_name, pn_jid);
		CREATE TABLE IF NOT EXISTS contact_names (
			session_name TEXT NOT NULL,
			jid TEXT NOT NULL,
			full_name TEXT NOT NULL DEFAULT '',
			first_name TEXT NOT NULL DEFAULT '',
			business_name TEXT NOT NULL DEFAULT '',
			push_name TEXT NOT NULL DEFAULT '',
			redacted_phone TEXT NOT NULL DEFAULT '',
			updated_at INTEGER NOT NULL DEFAULT 0,
			PRIMARY KEY (session_name, jid)
		);
		CREATE INDEX IF NOT EXISTS idx_messages_sess_from ON messages(session_name, from_jid);
		CREATE INDEX IF NOT EXISTS idx_messages_sess_to ON messages(session_name, to_jid);
	`)
	if err != nil {
		return err
	}
	// Idempotent schema upgrades for existing engine-cache-v2.db files
	for _, alter := range []string{
		`ALTER TABLE chats ADD COLUMN is_archived INTEGER NOT NULL DEFAULT 0`,
		`ALTER TABLE chats ADD COLUMN is_pinned INTEGER NOT NULL DEFAULT 0`,
		`ALTER TABLE chats ADD COLUMN is_channel INTEGER NOT NULL DEFAULT 0`,
		`ALTER TABLE chats ADD COLUMN muted_until INTEGER NOT NULL DEFAULT 0`,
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
		`ALTER TABLE messages ADD COLUMN is_edited INTEGER NOT NULL DEFAULT 0`,
		`ALTER TABLE messages ADD COLUMN is_revoked INTEGER NOT NULL DEFAULT 0`,
		`ALTER TABLE messages ADD COLUMN is_forwarded INTEGER NOT NULL DEFAULT 0`,
		`ALTER TABLE messages ADD COLUMN forwarding_score INTEGER NOT NULL DEFAULT 0`,
		`ALTER TABLE messages ADD COLUMN pinned_until INTEGER`,
		`ALTER TABLE messages ADD COLUMN deleted_for_me INTEGER NOT NULL DEFAULT 0`,
	} {
		_, _ = db.Exec(alter)
	}
	// Pohon komunitas persisten + relasi chats.community_* (issue 7).
	if err := ensureCommunitySchema(db); err != nil {
		return err
	}
	// Issue 5: sticker library/packs/pending tables + legacy migration.
	return ensureStickerSchema(db)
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
	// Issue 5: without this, whatsmeow suppresses app-state events
	// during initial full sync, so favoriteSticker mutations from the
	// phone would never reach handleStickerAppState.
	client.EmitAppStateEventsOnFullSync = true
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
				if r.qrFirstAt.IsZero() {
					r.qrFirstAt = time.Now()
				}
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
				r.qrFirstAt = time.Time{}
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

type extractedMedia struct {
	msgType         string
	body            string
	mime            string
	filename        string
	fileSize        int64
	durationS       int64
	protoB64        string
	thumbB64        string
	quotedID        string
	quotedSender    string
	quotedBody      string
	isViewOnce      bool
	ephemeralSecs   int64
	isForwarded     bool
	forwardingScore int64
	sticker         *stickerMeta
	stickerPackID   string
	stickerPackName string
	stickerPackPub  string
	stickerPackDesc string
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
	case pollOf(qm) != nil:
		return strings.TrimSpace("[Polling] " + pollOf(qm).GetName())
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

func extractMessageAndMediaInner(m *waE2E.Message) extractedMedia {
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
	if lottie := m.GetLottieStickerMessage(); lottie != nil && lottie.GetMessage() != nil {
		inner := extractMessageAndMedia(lottie.GetMessage())
		if inner.sticker != nil {
			inner.sticker.IsLottie = true
		}
		return inner
	}
	if stk := m.GetStickerMessage(); stk != nil {
		b, _ := proto.Marshal(stk)
		meta := stickerMetaFromMessage(stk)
		qid, qs, qb := extractContextQuote(stk.GetContextInfo())
		return extractedMedia{
			msgType: "sticker", body: "[Stiker]", mime: stk.GetMimetype(),
			protoB64: base64.StdEncoding.EncodeToString(b),
			quotedID: qid, quotedSender: qs, quotedBody: qb,
			ephemeralSecs: ephemSecs, sticker: &meta,
		}
	}
	if pack := m.GetStickerPackMessage(); pack != nil {
		b, _ := proto.Marshal(pack)
		body := "[Paket stiker]"
		if pack.GetName() != "" {
			body = "[Paket stiker] " + pack.GetName()
		}
		if pack.GetCaption() != "" {
			body = pack.GetCaption()
		}
		qid, qs, qb := extractContextQuote(pack.GetContextInfo())
		return extractedMedia{
			msgType: "sticker_pack", body: body, mime: "image/webp",
			protoB64: base64.StdEncoding.EncodeToString(b),
			quotedID: qid, quotedSender: qs, quotedBody: qb,
			ephemeralSecs:   ephemSecs,
			stickerPackID:   pack.GetStickerPackID(),
			stickerPackName: pack.GetName(),
			stickerPackPub:  pack.GetPublisher(),
			stickerPackDesc: pack.GetPackDescription(),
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

// --- Issue 3: bendera chat tersinkron (arsip/pin/mute/channel) ---

func boolToInt64(b bool) int64 {
	if b {
		return 1
	}
	return 0
}

// mutedUntilFromMuteAction: MuteAction app-state -> muted_until detik
// Unix domain app (0 = tidak bisu, -1 = selamanya). MuteEndTimestamp
// app-state adalah milidetik (-1 = selamanya).
func mutedUntilFromMuteAction(muted bool, muteEndTimestampMs int64) int64 {
	if !muted {
		return 0
	}
	if muteEndTimestampMs <= 0 {
		return -1
	}
	return muteEndTimestampMs / 1000
}

// normalizeHistoryMuteEndTime: Conversation.muteEndTime history sync
// -> muted_until detik Unix. Nilai lapangan bisa detik, milidetik,
// atau sentinel sangat besar untuk "selamanya".
func normalizeHistoryMuteEndTime(v uint64) int64 {
	if v == 0 {
		return 0
	}
	if v > 4102444800000 { // 2100-01-01 dalam milidetik
		return -1
	}
	if v > 4102444800 { // di atas 2100 dalam detik -> pasti milidetik
		return int64(v / 1000)
	}
	return int64(v)
}

// statusCutoffUnix: batas bawah status yang masih ditampilkan (24 jam).
func statusCutoffUnix(now time.Time) int64 {
	return now.Add(-24 * time.Hour).Unix()
}

// updateChatFlagColumns memperbarui kolom bendera cache chat. Hanya
// kolom bendera yang diizinkan; nama kolom tidak dari input luar.
func (e *Engine) updateChatFlagColumns(sessionName, chatID string, cols map[string]int64) {
	for col, val := range cols {
		switch col {
		case "is_archived", "is_pinned", "is_channel", "muted_until", "unread_count":
			_, _ = e.cacheDB.Exec(
				`UPDATE chats SET `+col+` = ? WHERE session_name = ? AND chat_id = ?`,
				val, sessionName, chatID)
		}
	}
}

// broadcastChatState memberi tahu UI bendera satu chat berubah (dari
// HP/perangkat lain) agar halaman langsung mencerminkannya.
func (e *Engine) broadcastChatState(r *SessionRunner, chatID string, fields map[string]any) {
	payload := map[string]any{"chatId": chatID}
	for k, v := range fields {
		payload[k] = v
	}
	e.broadcast(wsEnvelope{
		ID:      fmt.Sprintf("chatstate-%s-%d", r.name, time.Now().UnixNano()),
		Event:   "chat.state",
		Session: r.name,
		Payload: payload,
	})
}

// reconcileChatSettings menyelaraskan bendera cache dengan
// LocalChatSettings whatsmeow (hasil app-state sync, termasuk full
// sync saat reconnect), menutup celah event yang terlewat selagi
// engine mati.
func (e *Engine) reconcileChatSettings(r *SessionRunner) {
	if r == nil || r.client == nil || r.client.Store == nil || r.client.Store.ChatSettings == nil {
		return
	}
	rows, err := e.cacheDB.Query(`SELECT chat_id FROM chats WHERE session_name = ?`, r.name)
	if err != nil {
		return
	}
	var chatIDs []string
	for rows.Next() {
		var id string
		if rows.Scan(&id) == nil && id != "" && id != "status@broadcast" {
			chatIDs = append(chatIDs, id)
		}
	}
	rows.Close()
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	for _, chatID := range chatIDs {
		jid, err := types.ParseJID(chatID)
		if err != nil {
			continue
		}
		settings, err := r.client.Store.ChatSettings.GetChatSettings(ctx, jid)
		if err != nil || !settings.Found {
			continue
		}
		var mutedUntil int64
		if !settings.MutedUntil.IsZero() {
			if settings.MutedUntil.Year() >= 9999 {
				mutedUntil = -1
			} else {
				mutedUntil = settings.MutedUntil.Unix()
			}
		}
		e.updateChatFlagColumns(r.name, chatID, map[string]int64{
			"is_archived": boolToInt64(settings.Archived),
			"is_pinned":   boolToInt64(settings.Pinned),
			"muted_until": mutedUntil,
		})
	}
}

// refreshSubscribedNewsletters mengambil daftar channel yang diikuti
// langsung dari WhatsApp dan menyelaraskan cache: channel baru masuk,
// yang sudah ditinggalkan ditandai is_channel = 0. Error dikembalikan
// agar pemanggil bisa membedakan "gagal" dari "tidak ada channel".
func (e *Engine) refreshSubscribedNewsletters(r *SessionRunner) error {
	if r == nil || r.client == nil {
		return fmt.Errorf("klien WhatsApp belum tersedia")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	newsletters, err := r.client.GetSubscribedNewsletters(ctx)
	if err != nil {
		return err
	}
	keep := make([]string, 0, len(newsletters))
	for _, nl := range newsletters {
		nid := nl.ID.ToNonAD().String()
		if nid == "" {
			continue
		}
		nname := strings.TrimSpace(nl.ThreadMeta.Name.Text)
		if nname == "" {
			nname = nid
		}
		_, _ = e.cacheDB.Exec(`
			INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body, is_channel)
			VALUES (?, ?, ?, 0, 0, '', 1)
			ON CONFLICT(session_name, chat_id) DO UPDATE SET
				name = CASE WHEN excluded.name != excluded.chat_id THEN excluded.name ELSE chats.name END,
				is_channel = 1
		`, r.name, nid, nname)
		keep = append(keep, nid)
	}
	if len(keep) == 0 {
		_, _ = e.cacheDB.Exec(
			`UPDATE chats SET is_channel = 0 WHERE session_name = ? AND is_channel = 1`, r.name)
		return nil
	}
	placeholders := strings.TrimSuffix(strings.Repeat("?,", len(keep)), ",")
	args := make([]any, 0, len(keep)+1)
	args = append(args, r.name)
	for _, id := range keep {
		args = append(args, id)
	}
	_, _ = e.cacheDB.Exec(
		`UPDATE chats SET is_channel = 0 WHERE session_name = ? AND is_channel = 1 AND chat_id NOT IN (`+placeholders+`)`,
		args...)
	return nil
}

func (e *Engine) onWAEvent(r *SessionRunner, rawEvt any) {
	switch evt := rawEvt.(type) {
	case *events.Connected:
		e.setSessionStatus(r, "WORKING")
		go e.syncGroupsAndChannels(r)
		go e.refreshIdentityAndHeal(r)
	case *events.Disconnected:
		e.setSessionStatus(r, "STARTING")
	case *events.LoggedOut:
		r.mu.Lock()
		r.latestQR = ""
		r.mu.Unlock()
		e.setSessionStatus(r, "STOPPED")
	case *events.JoinedGroup:
		// Grup/komunitas baru diikuti: segarkan pohon komunitas.
		go e.syncGroupsAndChannels(r)
	case *events.GroupInfo:
		// Perubahan relasi/nama grup (link/unlink ke komunitas, rename,
		// hapus) membuat pohon basi; sinkronkan ulang di latar.
		if evt.Link != nil || evt.Unlink != nil || evt.Name != nil || evt.Delete != nil {
			go e.syncGroupsAndChannels(r)
		}
	case *events.NewsletterJoin:
		e.onNewsletterJoin(r, evt)
	case *events.NewsletterLeave:
		e.onNewsletterLeave(r, evt)
	case *events.Receipt:
		e.handleReceiptEvent(r, evt)
	case *events.Archive:
		chatID := evt.JID.ToNonAD().String()
		archived := evt.Action.GetArchived()
		e.updateChatFlagColumns(r.name, chatID, map[string]int64{"is_archived": boolToInt64(archived)})
		e.broadcastChatState(r, chatID, map[string]any{"archived": archived})
	case *events.Pin:
		chatID := evt.JID.ToNonAD().String()
		pinned := evt.Action.GetPinned()
		e.updateChatFlagColumns(r.name, chatID, map[string]int64{"is_pinned": boolToInt64(pinned)})
		e.broadcastChatState(r, chatID, map[string]any{"pinned": pinned})
	case *events.Mute:
		chatID := evt.JID.ToNonAD().String()
		mutedUntil := mutedUntilFromMuteAction(evt.Action.GetMuted(), evt.Action.GetMuteEndTimestamp())
		e.updateChatFlagColumns(r.name, chatID, map[string]int64{"muted_until": mutedUntil})
		e.broadcastChatState(r, chatID, map[string]any{"mutedUntil": mutedUntil})
	case *events.MarkChatAsRead:
		chatID := evt.JID.ToNonAD().String()
		if evt.Action.GetRead() {
			e.updateChatFlagColumns(r.name, chatID, map[string]int64{"unread_count": 0})
			e.broadcastChatState(r, chatID, map[string]any{"unreadCount": int64(0)})
		}
	case *events.NewsletterMuteChange:
		chatID := evt.ID.ToNonAD().String()
		var mutedUntil int64
		if evt.Mute == types.NewsletterMuteOn {
			mutedUntil = -1
		}
		e.updateChatFlagColumns(r.name, chatID, map[string]int64{"muted_until": mutedUntil})
		e.broadcastChatState(r, chatID, map[string]any{"mutedUntil": mutedUntil})
	case *events.NewsletterLiveUpdate:
		// LiveUpdate tidak membawa isi pesan (hanya server ID); yang
		// diperbarui jujur adalah waktu aktivitas channel, lalu UI
		// yang membuka halaman Channel diminta memuat ulang.
		chatID := evt.JID.ToNonAD().String()
		if !evt.Time.IsZero() {
			_, _ = e.cacheDB.Exec(
				`UPDATE chats SET last_message_ts = MAX(last_message_ts, ?) WHERE session_name = ? AND chat_id = ?`,
				evt.Time.Unix(), r.name, chatID)
		}
		e.broadcast(wsEnvelope{
			ID:      fmt.Sprintf("channel-%s-%d", r.name, time.Now().UnixNano()),
			Event:   "channel.updated",
			Session: r.name,
			Payload: map[string]any{"chatId": chatID},
		})
	case *events.AppState:
		e.handleStickerAppState(r, evt)
	case *events.DeleteForMe:
		chatID := e.canonicalChatID(r, evt.ChatJID.ToNonAD().String())
		_, _ = e.cacheDB.Exec(`UPDATE messages SET deleted_for_me = 1 WHERE session_name = ? AND message_id = ?`, r.name, evt.MessageID)
		e.broadcast(wsEnvelope{
			ID:      "delete-for-me-" + evt.MessageID,
			Event:   "message.delete_for_me",
			Session: r.name,
			Payload: map[string]any{"messageId": evt.MessageID, "chatId": chatID},
		})
	case *events.Message:
		// Edit/revoke/pin masuk adalah aksi atas pesan lama, bukan bubble baru.
		if e.protocolAction(r, e.canonicalChatID(r, evt.Info.Chat.ToNonAD().String()), evt.Info.ID, evt.Message, evt.Info.Timestamp.Unix()) {
			return
		}
		em := extractMessageAndMedia(evt.Message)
		if em.isViewOnce || em.body == "" {
			return
		}
		// Learn LID<->PN mappings from alternate addresses (issue 1).
		e.recordAltPair(r, evt.Info.Sender, evt.Info.SenderAlt)
		e.recordAltPair(r, evt.Info.Chat, evt.Info.RecipientAlt)
		if !evt.Info.IsGroup && !evt.Info.IsFromMe {
			e.recordAltPair(r, evt.Info.Chat, evt.Info.SenderAlt)
		}
		chatID := e.canonicalChatID(r, evt.Info.Chat.ToNonAD().String())
		fromJID := e.canonicalChatID(r, evt.Info.Sender.ToNonAD().String())
		toJID := chatID
		if !evt.Info.IsFromMe && r.client.Store.ID != nil {
			toJID = e.canonicalChatID(r, r.client.Store.ID.ToNonAD().String())
		}
		ts := evt.Info.Timestamp.Unix()
		msgID := evt.Info.ID
		fallbackName := evt.Info.PushName
		if evt.Info.IsFromMe {
			fallbackName = ""
		} else if evt.Info.PushName != "" {
			e.upsertContactNames(r.name, fromJID, contactNames{Push: evt.Info.PushName})
		}
		name := e.resolveChatName(r, chatID, fallbackName)
		_, senderName, senderPhone := e.resolveSenderDisplay(r, fromJID, fallbackName)
		var isChan int64 = 0
		if strings.HasSuffix(chatID, "@newsletter") {
			isChan = 1
		}
		e.saveMessage(r.name, msgID, chatID, name, fromJID, toJID, evt.Info.IsFromMe, em, ts, -1, -1, -1, isChan)

		if em.sticker != nil {
			meta := *em.sticker
			if evt.Info.IsFromMe && meta.LastSentTS == 0 {
				meta.LastSentTS = ts
			}
			go func() {
				result := e.ingestStickers(context.Background(), r, []stickerIngest{{
					Meta: meta, Recent: evt.Info.IsFromMe, Source: "message",
				}})
				if meta.SHA256 != "" {
					if lp := e.stickerLocalPath(meta.SHA256); lp != "" {
						_, _ = e.cacheDB.Exec(`UPDATE messages SET media_local_path = ? WHERE session_name = ? AND message_id = ?`, lp, r.name, msgID)
					}
				}
				e.broadcastStickersUpdated(r, result, "message")
			}()
		}
		if em.stickerPackID != "" {
			e.discoverPackAsync(r, em.stickerPackID, em.stickerPackName, em.stickerPackPub, em.stickerPackDesc)
		}

		if chatID == "status@broadcast" {
			// Status live sudah tersimpan cache oleh saveMessage; UI
			// cukup diminta memuat ulang halaman Status, dan tidak
			// dibuatkan chat semu status@broadcast di daftar chat.
			e.broadcast(wsEnvelope{
				ID:      msgID,
				Event:   "status.updated",
				Session: r.name,
				Payload: map[string]any{"id": msgID, "senderJid": fromJID, "timestamp": ts},
			})
		} else {
			e.broadcast(wsEnvelope{
				ID:      msgID,
				Event:   "message",
				Session: r.name,
				Payload: map[string]any{
					"id":              msgID,
					"from":            chatID,
					"to":              chatID,
					"fromMe":          evt.Info.IsFromMe,
					"body":            em.body,
					"timestamp":       ts,
					"ack":             1,
					"type":            em.msgType,
					"senderJid":       fromJID,
					"senderName":      senderName,
					"senderPhone":     senderPhone,
					"quotedId":        em.quotedID,
					"quotedBody":      em.quotedBody,
					"isForwarded":     em.isForwarded,
					"forwardingScore": em.forwardingScore,
				},
			})
		}
	case *events.HistorySync:
		if evt.Data == nil {
			return
		}
		e.ingestHistoryIdentity(r, evt.Data)
		syncedCount := 0
		var stickerBatch []stickerIngest
		discoveredPacks := make(map[string]extractedMedia)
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
			if em.sticker != nil {
				meta := *em.sticker
				if fromMe && meta.LastSentTS == 0 {
					meta.LastSentTS = ts
				}
				stickerBatch = append(stickerBatch, stickerIngest{Meta: meta, Recent: fromMe, Source: "message"})
			}
			if em.stickerPackID != "" {
				discoveredPacks[em.stickerPackID] = em
			}
		}

		for _, conv := range evt.Data.GetConversations() {
			rawChatID := conv.GetID()
			if rawChatID == "" || strings.HasSuffix(rawChatID, "@broadcast") {
				continue
			}
			chatID := e.canonicalChatID(r, rawChatID)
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
				if em.sticker != nil {
					meta := *em.sticker
					if fromMe && meta.LastSentTS == 0 {
						meta.LastSentTS = ts
					}
					stickerBatch = append(stickerBatch, stickerIngest{Meta: meta, Recent: fromMe, Source: "message"})
				}
				if em.stickerPackID != "" {
					discoveredPacks[em.stickerPackID] = em
				}
				syncedCount++
			}
			if convTS := int64(conv.GetConversationTimestamp()); convTS > lastTS {
				lastTS = convTS
			}
			// Setiap percakapan history wajib jadi baris chat, termasuk
			// yang tanpa pesan/timestamp (arsip/channel lama), agar
			// halaman Arsip/Channel tidak kosong padahal data ada.
			mutedUntil := normalizeHistoryMuteEndTime(conv.GetMuteEndTime())
			_, _ = e.cacheDB.Exec(`
				INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body, is_archived, is_pinned, is_channel, muted_until)
				VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
				ON CONFLICT(session_name, chat_id) DO UPDATE SET
					name = CASE
						WHEN excluded.name GLOB '*[^0-9+() .-]*' AND excluded.name NOT IN ('Pengguna WhatsApp', 'Grup', 'Saluran WhatsApp') THEN excluded.name
						WHEN (chats.name = '' OR chats.name = chats.chat_id OR chats.name LIKE '%@%' OR chats.name NOT GLOB '*[^0-9+() .-]*') AND excluded.name != '' THEN excluded.name
						ELSE chats.name END,
					unread_count = excluded.unread_count,
					is_archived = excluded.is_archived,
					is_pinned = excluded.is_pinned,
					is_channel = MAX(chats.is_channel, excluded.is_channel),
					muted_until = excluded.muted_until,
					last_message_ts = MAX(chats.last_message_ts, excluded.last_message_ts),
					last_message_body = CASE WHEN excluded.last_message_body != '' AND excluded.last_message_ts >= chats.last_message_ts THEN excluded.last_message_body ELSE chats.last_message_body END
			`, r.name, chatID, name, unread, lastTS, lastBody, archived, pinned, isChan, mutedUntil)
		}

		e.ingestHistoryStickers(r, evt.Data.GetRecentStickers(), evt.Data.GetFavoriteStickers())
		if len(stickerBatch) > 0 {
			batch := stickerBatch
			go func() {
				result := e.ingestStickers(context.Background(), r, batch)
				log.Printf("[%s] sticker message harvest: total=%d ready=%d failed=%d",
					r.name, result.Total, result.Ready, result.Failed)
				e.broadcastStickersUpdated(r, result, "history-messages")
			}()
		}
		for _, em := range discoveredPacks {
			e.discoverPackAsync(r, em.stickerPackID, em.stickerPackName, em.stickerPackPub, em.stickerPackDesc)
		}

		e.healIdentityCache(r)

		e.broadcast(wsEnvelope{
			ID:      fmt.Sprintf("history-%s-%d", r.name, time.Now().UnixNano()),
			Event:   "history.synced",
			Session: r.name,
			Payload: map[string]any{
				"status":   "WORKING",
				"messages": syncedCount,
			},
		})
	case *events.Contact:
		e.onContactEvent(r, evt)
	case *events.PushName:
		e.onPushNameEvent(r, evt)
	case *events.BusinessName:
		e.onBusinessNameEvent(r, evt)
	case *events.AppStateSyncComplete:
		// Bendera chat (arsip/pin/mute) yang berubah selagi engine mati
		// diselaraskan dari LocalChatSettings (issue 3).
		go func() {
			e.reconcileChatSettings(r)
			e.broadcast(wsEnvelope{
				ID:      fmt.Sprintf("chatflags-%s-%d", r.name, time.Now().UnixNano()),
				Event:   "chat.flags.synced",
				Session: r.name,
				Payload: map[string]any{"status": "WORKING"},
			})
		}()
		// Saved contacts arrive via critical_unblock_low full sync, which
		// writes straight into whatsmeow's store without per-contact
		// events: pull the full list and heal names.
		if string(evt.Name) == "critical_unblock_low" {
			go e.refreshIdentityAndHeal(r)
		}
	case *events.OfflineSyncCompleted:
		go e.refreshIdentityAndHeal(r)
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
	sr, _ := e.getSession(sessionName)
	if chatID != "status@broadcast" {
		chatID = e.canonicalChatID(sr, chatID)
	}
	if fromJID != "" {
		fromJID = e.canonicalChatID(sr, fromJID)
	}
	if toJID != "" && toJID != "status@broadcast" {
		toJID = e.canonicalChatID(sr, toJID)
	}
	if chatID != "status@broadcast" {
		resolved := e.resolveChatName(sr, chatID, chatName)
		if isPlaceholderName(resolved, chatID) && e.cacheDB != nil {
			var existing string
			if err := e.cacheDB.QueryRow(
				`SELECT name FROM chats WHERE session_name = ? AND chat_id = ?`,
				sessionName, chatID).Scan(&existing); err == nil && !isPlaceholderName(existing, chatID) {
				resolved = existing
			}
		}
		chatName = resolved
	}
	senderName := ""
	senderPhone := ""
	if !fromMe && fromJID != "" {
		if jid, ok := parseNormalizedJID(fromJID); ok && isUserServer(jid.Server) {
			_, senderName, senderPhone = e.resolveSenderDisplay(sr, fromJID, "")
		}
	}
	if em.quotedSender != "" {
		em.quotedSender = e.resolveQuotedSender(sr, em.quotedSender)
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
		INSERT INTO messages (session_name, message_id, chat_id, from_jid, to_jid, from_me, body, msg_type, media_mime, media_filename, media_proto_b64, media_thumb_b64, sender_name, sender_phone, quoted_id, quoted_sender, quoted_body, file_size, duration_s, expires_at, timestamp, is_forwarded, forwarding_score)
		VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
		ON CONFLICT(session_name, message_id) DO UPDATE SET
			body = CASE WHEN COALESCE(messages.is_revoked,0) = 1 THEN messages.body ELSE excluded.body END,
			msg_type = CASE WHEN COALESCE(messages.is_revoked,0) = 1 THEN messages.msg_type ELSE excluded.msg_type END,
			is_forwarded = MAX(COALESCE(messages.is_forwarded,0), excluded.is_forwarded),
			forwarding_score = MAX(COALESCE(messages.forwarding_score,0), excluded.forwarding_score),
			media_proto_b64 = CASE WHEN excluded.media_proto_b64 != '' THEN excluded.media_proto_b64 ELSE messages.media_proto_b64 END,
			media_thumb_b64 = CASE WHEN excluded.media_thumb_b64 != '' THEN excluded.media_thumb_b64 ELSE messages.media_thumb_b64 END,
			sender_name = CASE
				WHEN excluded.sender_name GLOB '*[^0-9+() .-]*' AND excluded.sender_name NOT IN ('Pengguna WhatsApp', 'Grup', 'Saluran WhatsApp') THEN excluded.sender_name
				WHEN (messages.sender_name = '' OR messages.sender_name LIKE '%@%' OR messages.sender_name NOT GLOB '*[^0-9+() .-]*') AND excluded.sender_name != '' THEN excluded.sender_name
				ELSE messages.sender_name END,
			sender_phone = excluded.sender_phone,
			quoted_id = CASE WHEN excluded.quoted_id != '' THEN excluded.quoted_id ELSE messages.quoted_id END,
			quoted_sender = CASE WHEN excluded.quoted_sender != '' THEN excluded.quoted_sender ELSE messages.quoted_sender END,
			quoted_body = CASE WHEN excluded.quoted_body != '' THEN excluded.quoted_body ELSE messages.quoted_body END,
			file_size = CASE WHEN excluded.file_size > 0 THEN excluded.file_size ELSE messages.file_size END,
			duration_s = CASE WHEN excluded.duration_s > 0 THEN excluded.duration_s ELSE messages.duration_s END,
			expires_at = CASE WHEN excluded.expires_at > 0 THEN excluded.expires_at ELSE messages.expires_at END
	`, sessionName, msgID, chatID, fromJID, toJID, fromMeInt, em.body, em.msgType, em.mime, em.filename, em.protoB64, em.thumbB64, senderName, senderPhone, em.quotedID, quotedSender, em.quotedBody, em.fileSize, em.durationS, expiresAt, ts, boolToInt64(em.isForwarded), em.forwardingScore)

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
				name = CASE
					WHEN excluded.name GLOB '*[^0-9+() .-]*' AND excluded.name NOT IN ('Pengguna WhatsApp', 'Grup', 'Saluran WhatsApp') THEN excluded.name
					WHEN (chats.name = '' OR chats.name = chats.chat_id OR chats.name LIKE '%@%' OR chats.name NOT GLOB '*[^0-9+() .-]*') AND excluded.name != '' THEN excluded.name
					ELSE chats.name END,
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
				name = CASE
					WHEN excluded.name GLOB '*[^0-9+() .-]*' AND excluded.name NOT IN ('Pengguna WhatsApp', 'Grup', 'Saluran WhatsApp') THEN excluded.name
					WHEN (chats.name = '' OR chats.name = chats.chat_id OR chats.name LIKE '%@%' OR chats.name NOT GLOB '*[^0-9+() .-]*') AND excluded.name != '' THEN excluded.name
					ELSE chats.name END,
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
	case strings.Contains(lower, "gif"):
		return ".gif"
	case strings.Contains(lower, "heic"):
		return ".heic"
	case strings.Contains(lower, "heif"):
		return ".heif"
	case strings.Contains(lower, "bmp"):
		return ".bmp"
	case strings.Contains(lower, "tiff"):
		return ".tiff"
	case strings.Contains(lower, "mp4"):
		return ".mp4"
	case strings.Contains(lower, "webm"):
		return ".webm"
	case strings.Contains(lower, "quicktime"):
		return ".mov"
	case strings.Contains(lower, "matroska"):
		return ".mkv"
	case strings.Contains(lower, "3gpp"):
		return ".3gp"
	case strings.Contains(lower, "x-msvideo"):
		return ".avi"
	case strings.Contains(lower, "ogg"):
		return ".ogg"
	case strings.Contains(lower, "mpeg") && strings.HasPrefix(lower, "video/"):
		return ".mpg"
	case strings.Contains(lower, "mpeg") || strings.Contains(lower, "mp3"):
		return ".mp3"
	case strings.Contains(lower, "aac"):
		return ".m4a"
	case strings.Contains(lower, "wav"):
		return ".wav"
	case strings.Contains(lower, "pdf"):
		return ".pdf"
	}
	if ext := filepath.Ext(fallbackName); len(ext) > 1 && len(ext) <= 8 {
		return strings.ToLower(ext)
	}
	return ".bin"
}

// writeMediaCacheFile menulis berkas cache media secara atomik. Berkas
// lama dengan ukuran sama dipakai ulang; berkas terpotong (crash saat
// menulis) diganti, bukan disajikan selamanya.
func writeMediaCacheFile(localPath string, data []byte) error {
	if st, err := os.Stat(localPath); err == nil && st.Size() == int64(len(data)) {
		return nil
	}
	tmp := localPath + ".tmp"
	if err := os.WriteFile(tmp, data, 0o600); err != nil {
		return err
	}
	if err := os.Rename(tmp, localPath); err != nil {
		// Windows: rename ke berkas yang sudah ada bisa gagal.
		if rmErr := os.Remove(localPath); rmErr == nil {
			if err2 := os.Rename(tmp, localPath); err2 == nil {
				return nil
			}
		}
		_ = os.Remove(tmp)
		return err
	}
	return nil
}

// mediaDownloadErrorMessage menerjemahkan kegagalan unduh whatsmeow
// menjadi pesan yang bisa ditindaklanjuti. Media lama bisa kedaluwarsa
// di server WhatsApp (DirectPath tidak lagi berlaku); media-retry ke
// pengirim tidak selalu dijawab, jadi jangan pura-pura berhasil.
func mediaDownloadErrorMessage(err error) string {
	if err == nil {
		return ""
	}
	lower := strings.ToLower(err.Error())
	for _, marker := range []string{"404", "403", "410", "expired", "not found", "no such", "gone"} {
		if strings.Contains(lower, marker) {
			return "media lama mungkin sudah kedaluwarsa di server WhatsApp; minta pengirim mengirim ulang"
		}
	}
	return err.Error()
}

func writeThumbJPEG(w http.ResponseWriter, thumbB64 string) bool {
	if thumbB64 == "" {
		return false
	}
	tb, err := base64.StdEncoding.DecodeString(thumbB64)
	if err != nil || len(tb) == 0 {
		return false
	}
	w.Header().Set("Content-Type", "image/jpeg")
	w.Header().Set("X-Media-Thumb", "1")
	w.WriteHeader(http.StatusOK)
	_, _ = w.Write(tb)
	return true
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

	if err := writeMediaCacheFile(localPath, data); err != nil {
		return "", nil, err
	}

	_, _ = e.cacheDB.Exec(`
		UPDATE messages SET media_local_path = ? WHERE session_name = ? AND message_id = ?
	`, localPath, r.name, msgID)

	if isStickerLib || msgType == "sticker" {
		_, _ = e.cacheDB.Exec(`
			INSERT INTO stickers (sha256, session_name, local_path, mimetype, is_favorite, updated_at)
			VALUES (?, ?, ?, ?, 0, ?)
			ON CONFLICT(sha256) DO UPDATE SET local_path = excluded.local_path, updated_at = excluded.updated_at
		`, hashHex, r.name, localPath, mime, time.Now().Unix())
		e.applyLibraryRelation(r.name, stickerIngest{
			Meta: stickerMeta{SHA256: hashHex}, Source: "message",
		})
		_, _ = e.cacheDB.Exec(`DELETE FROM sticker_pending WHERE session_name = ? AND sha256 = ?`, r.name, hashHex)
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
	hash := strings.ToLower(strings.TrimPrefix(r.URL.Path, "/api/stickers/"))
	if len(hash) != 64 || decodeStickerIndexHash(hash) != hash {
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
	case sub == "groups" && r.Method == http.MethodPost:
		e.handleCreateGroup(w, r, sr, false)

	case sub == "communities" && r.Method == http.MethodPost:
		e.handleCreateGroup(w, r, sr, true)

	case sub == "channels" && r.Method == http.MethodPost:
		e.handleCreateChannel(w, r, sr)

	case sub == "groups/invite-info":
		e.handleGroupInviteInfo(w, r, sr)

	case sub == "groups/join":
		e.handleJoinGroup(w, r, sr)

	case strings.HasPrefix(sub, "groups/") && strings.HasSuffix(sub, "/participants"):
		groupJID := strings.TrimSuffix(strings.TrimPrefix(sub, "groups/"), "/participants")
		e.handleGroupParticipants(w, r, sr, groupJID)

	case strings.HasPrefix(sub, "groups/") && strings.HasSuffix(sub, "/settings"):
		groupJID := strings.TrimSuffix(strings.TrimPrefix(sub, "groups/"), "/settings")
		e.handleGroupSettings(w, r, sr, groupJID)

	case strings.HasPrefix(sub, "groups/") && strings.HasSuffix(sub, "/invite-link"):
		groupJID := strings.TrimSuffix(strings.TrimPrefix(sub, "groups/"), "/invite-link")
		e.handleGroupInviteLink(w, r, sr, groupJID)

	case sub == "contacts/blocked":
		e.handleBlockedContacts(w, r, sr)

	case strings.HasPrefix(sub, "contacts/") && strings.HasSuffix(sub, "/block"):
		contactJID := strings.TrimSuffix(strings.TrimPrefix(sub, "contacts/"), "/block")
		e.handleBlockContact(w, r, sr, contactJID, true)

	case strings.HasPrefix(sub, "contacts/") && strings.HasSuffix(sub, "/unblock"):
		contactJID := strings.TrimSuffix(strings.TrimPrefix(sub, "contacts/"), "/unblock")
		e.handleBlockContact(w, r, sr, contactJID, false)

	case strings.HasPrefix(sub, "contacts/") && strings.HasSuffix(sub, "/report"):
		contactJID := strings.TrimSuffix(strings.TrimPrefix(sub, "contacts/"), "/report")
		e.handleReportContact(w, r, sr, contactJID)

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
		// Hanya status < 24 jam; paginasi limit/offset dipakai worker
		// agar status yang masih berlaku tidak terdorong cap 100.
		// Kegagalan query adalah error jujur, bukan daftar kosong.
		limit := parseBoundedInt(r.URL.Query().Get("limit"), 100, 1, 200)
		offset := parseBoundedInt(r.URL.Query().Get("offset"), 0, 0, 100000)
		rows, err := e.cacheDB.Query(`
			SELECT message_id, from_jid, body, msg_type, media_local_path, timestamp, COALESCE(sender_name, '')
			FROM messages
			WHERE session_name = ? AND chat_id = 'status@broadcast' AND timestamp >= ?
			ORDER BY timestamp DESC, message_id ASC
			LIMIT ? OFFSET ?`, sessName, statusCutoffUnix(time.Now()), limit, offset)
		if err != nil {
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": err.Error()})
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
			canonFrom, resolvedName, senderPhone := e.resolveSenderDisplay(sr, fromJID, senderName)
			senderName = resolvedName
			out = append(out, map[string]any{
				"id":          id,
				"senderJid":   canonFrom,
				"senderName":  senderName,
				"senderPhone": senderPhone,
				"body":        body,
				"msgType":     msgType,
				"mediaPath":   mediaPath,
				"timestamp":   ts,
			})
		}
		if err := rows.Err(); err != nil {
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": err.Error()})
			return
		}
		writeJSON(w, http.StatusOK, out)

	case sub == "auth/request-code":
		e.handleRequestPairingCode(w, r, sr)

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

		jid, err := types.ParseJID(e.canonicalChatID(sr, chatID))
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
		e.handleListStickers(w, r, sr)

	case sub == "stickers/refresh":
		e.handleRefreshStickers(w, r, sr)

	case strings.HasPrefix(sub, "media/"):
		msgID := strings.TrimPrefix(sub, "media/")
		wantThumb := r.URL.Query().Get("thumb") == "1"
		var msgType, mime, fname, localPath, protoB64, thumbB64 string
		err := e.cacheDB.QueryRow(`
			SELECT msg_type, media_mime, media_filename, media_local_path, media_proto_b64, media_thumb_b64
			FROM messages WHERE session_name = ? AND message_id = ?
		`, sessName, msgID).Scan(&msgType, &mime, &fname, &localPath, &protoB64, &thumbB64)
		if err != nil {
			writeJSON(w, http.StatusNotFound, map[string]string{"error": "metadata media tidak ditemukan"})
			return
		}

		if wantThumb {
			// Pratinjau instan dari JPEGThumbnail tertanam di proto
			// (foto/video/GIF). JANGAN mengunduh berkas penuh untuk
			// thumbnail: lambat, dan byte video tidak bisa didekode
			// sebagai gambar oleh client.
			if writeThumbJPEG(w, thumbB64) {
				return
			}
			if msgType == "sticker" {
				// Stiker tidak punya thumbnail terpisah; berkas WebP-nya
				// sendiri yang menjadi pratinjau (lanjut ke jalur penuh).
			} else if localPath != "" && msgType == "image" {
				// Foto yang sudah terunduh penuh: sajikan dari cache
				// lokal, client yang mengecilkan untuk bubble.
				if b, rerr := os.ReadFile(localPath); rerr == nil && len(b) > 0 {
					if mime == "" {
						mime = "image/jpeg"
					}
					w.Header().Set("Content-Type", mime)
					w.WriteHeader(http.StatusOK)
					_, _ = w.Write(b)
					return
				}
				writeJSON(w, http.StatusNotFound, map[string]string{"error": "thumbnail tidak tersedia untuk media ini"})
				return
			} else {
				writeJSON(w, http.StatusNotFound, map[string]string{"error": "thumbnail tidak tersedia untuk media ini"})
				return
			}
		}

		var data []byte
		if localPath != "" {
			if b, rerr := os.ReadFile(localPath); rerr == nil && len(b) > 0 {
				data = b
			}
		}
		if len(data) == 0 {
			if protoB64 == "" {
				// Jangan menyajikan thumbnail seolah berkas penuh.
				if thumbB64 != "" {
					w.Header().Set("X-Media-Thumb-Available", "1")
				}
				writeJSON(w, http.StatusNotFound, map[string]string{"error": "berkas media penuh tidak tersedia; media lama mungkin sudah kedaluwarsa di server WhatsApp"})
				return
			}
			lp, b, derr := e.downloadAndStoreMedia(sr, msgID, msgType, mime, protoB64, msgType == "sticker")
			if derr != nil {
				if thumbB64 != "" {
					w.Header().Set("X-Media-Thumb-Available", "1")
				}
				writeJSON(w, http.StatusBadGateway, map[string]string{"error": mediaDownloadErrorMessage(derr)})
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

	case strings.HasPrefix(sub, "chats/") && strings.Contains(sub, "/messages/"):
		e.handleMessageOpsRoute(w, r, sr, sub)

	case sub == "forwardMessage" && r.Method == http.MethodPost:
		e.handleForwardMessage(w, r, sr)

	case sub == "sendPoll" && r.Method == http.MethodPost:
		e.handleSendPoll(w, r, sr)

	case sub == "sendLocation" && r.Method == http.MethodPost:
		e.handleSendLocation(w, r, sr)

	case sub == "sendContactVcard" && r.Method == http.MethodPost:
		e.handleSendContact(w, r, sr)

	case sub == "chats/overview":
		limit := parseBoundedInt(r.URL.Query().Get("limit"), 150, 1, 200)
		offset := parseBoundedInt(r.URL.Query().Get("offset"), 0, 0, 100000)
		// Filter per halaman (issue 3): tanpa ini arsip/channel lama
		// terdorong keluar jendela 200 chat teratas dan halamannya
		// kosong selamanya. Worker memaginasi filter ini sampai habis.
		filter := r.URL.Query().Get("filter")
		where := `session_name = ? AND chat_id != 'status@broadcast' AND COALESCE(is_community_parent, 0) = 0`
		switch filter {
		case "", "all":
		case "archived":
			// Selaraskan dulu dari LocalChatSettings agar arsip yang
			// berubah selagi engine mati tetap tercermin.
			e.reconcileChatSettings(sr)
			where += ` AND is_archived = 1`
		case "channel":
			// Ambil daftar channel langsung dari WhatsApp; bila gagal
			// dan cache kosong, jujur error (bukan kosong palsu).
			if err := e.refreshSubscribedNewsletters(sr); err != nil {
				var cached int
				_ = e.cacheDB.QueryRow(
					`SELECT COUNT(*) FROM chats WHERE session_name = ? AND is_channel = 1 AND is_archived = 0`,
					sessName).Scan(&cached)
				if cached == 0 {
					writeJSON(w, http.StatusBadGateway, map[string]string{
						"error": "gagal memuat daftar channel dari WhatsApp: " + err.Error(),
					})
					return
				}
			}
			where += ` AND is_channel = 1 AND is_archived = 0`
		default:
			writeJSON(w, http.StatusBadRequest, map[string]string{"error": "filter tidak dikenal: " + filter})
			return
		}
		// Total jujur untuk UI (baris cache sebelum merge LID/PN;
		// duplikat identitas bisa membuat total sedikit lebih besar
		// dari jumlah chat unik yang tampil).
		var totalChats int64
		_ = e.cacheDB.QueryRow(`SELECT COUNT(*) FROM chats WHERE `+where, sessName).Scan(&totalChats)
		// Jendela halaman saja (limit+50 untuk merge duplikat LID/PN
		// di dalam jendela), bukan memuat offset+limit baris dari awal.
		fetch := limit + 50
		rows, err := e.cacheDB.Query(`
			SELECT chat_id, name, unread_count, last_message_ts, last_message_body, is_archived, is_pinned, is_channel, muted_until,
				COALESCE(community_jid, ''), COALESCE(community_name, ''), COALESCE(is_announcement, 0)
			FROM chats WHERE `+where+`
			ORDER BY is_pinned DESC, last_message_ts DESC, chat_id ASC LIMIT ? OFFSET ?
		`, sessName, fetch, offset)
		if err != nil {
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": err.Error()})
			return
		}
		defer rows.Close()
		type overviewRow struct {
			id, name, body, phone, lid, pn  string
			communityJID, communityName     string
			unread, ts, mutedUntil          int64
			archived, pinned, isChan, isAnn bool
		}
		merged := make([]*overviewRow, 0)
		byCanon := map[string]*overviewRow{}
		for rows.Next() {
			var id, name, body, communityJID, communityName string
			var unread, ts, archived, pinned, isChan, mutedUntil, isAnn int64
			if err := rows.Scan(&id, &name, &unread, &ts, &body, &archived, &pinned, &isChan, &mutedUntil, &communityJID, &communityName, &isAnn); err != nil {
				continue
			}
			ident := e.resolveIdentity(sr, id)
			row := &overviewRow{
				id: ident.Canon, name: e.resolveChatName(sr, ident.Canon, name), body: body,
				phone: ident.phone(), lid: ident.LID, pn: ident.PN,
				unread: unread, ts: ts,
				archived: archived != 0, pinned: pinned != 0,
				isChan:       isChan != 0 || strings.HasSuffix(ident.Canon, "@newsletter"),
				communityJID: communityJID, communityName: communityName,
				isAnn: isAnn != 0, mutedUntil: mutedUntil,
			}
			if prev, dup := byCanon[ident.Canon]; dup {
				if isPlaceholderName(prev.name, prev.id) && !isPlaceholderName(row.name, row.id) {
					prev.name = row.name
				}
				if row.ts > prev.ts {
					prev.ts, prev.body = row.ts, row.body
				}
				if row.unread > prev.unread {
					prev.unread = row.unread
				}
				prev.archived = prev.archived || row.archived
				prev.pinned = prev.pinned || row.pinned
				prev.isChan = prev.isChan || row.isChan
				if prev.phone == "" {
					prev.phone = row.phone
				}
				if prev.lid == "" {
					prev.lid = row.lid
				}
				if prev.pn == "" {
					prev.pn = row.pn
				}
				if prev.communityJID == "" {
					prev.communityJID = row.communityJID
					prev.communityName = row.communityName
				}
				prev.isAnn = prev.isAnn || row.isAnn
				if prev.mutedUntil == 0 {
					prev.mutedUntil = row.mutedUntil
				}
				continue
			}
			byCanon[ident.Canon] = row
			merged = append(merged, row)
		}
		out := make([]map[string]any, 0)
		for _, row := range merged {
			if len(out) >= limit {
				break
			}
			var commJID, commName any
			if row.communityJID != "" && row.communityJID != row.id {
				commJID = row.communityJID
				if row.communityName != "" {
					commName = row.communityName
				}
			}
			out = append(out, map[string]any{
				"id":             row.id,
				"communityJid":   commJID,
				"communityName":  commName,
				"isAnnouncement": row.isAnn,
				"name":           row.name,
				"phone":          row.phone,
				"lid":            row.lid,
				"pnJid":          row.pn,
				"unreadCount":    row.unread,
				"archived":       row.archived,
				"pinned":         row.pinned,
				"isChannel":      row.isChan,
				"mutedUntil":     row.mutedUntil,
				"lastMessage": map[string]any{
					"body":      row.body,
					"timestamp": row.ts,
				},
			})
		}
		if err := rows.Err(); err != nil {
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": err.Error()})
			return
		}
		w.Header().Set("X-Total-Count", strconv.FormatInt(totalChats, 10))
		hasMore := int64(offset+len(out)) < totalChats || len(merged) > limit
		w.Header().Set("X-Has-More", strconv.FormatBool(hasMore))
		writeJSON(w, http.StatusOK, out)

	case strings.HasPrefix(sub, "chats/") && strings.HasSuffix(sub, "/messages"):
		rawChatID := strings.TrimSuffix(strings.TrimPrefix(sub, "chats/"), "/messages")
		ident := e.resolveIdentity(sr, rawChatID)
		chatID := ident.Canon
		// Read history stored under either identity form (issue 1).
		altIDs := []string{chatID}
		for _, alt := range []string{ident.LID, ident.PN, normalizeJIDString(rawChatID)} {
			if alt == "" {
				continue
			}
			seen := false
			for _, existing := range altIDs {
				if existing == alt {
					seen = true
				}
			}
			if !seen {
				altIDs = append(altIDs, alt)
			}
		}
		placeholders := strings.TrimSuffix(strings.Repeat("?,", len(altIDs)), ",")
		limit := parseBoundedInt(r.URL.Query().Get("limit"), 50, 1, 50)
		offset := parseBoundedInt(r.URL.Query().Get("offset"), 0, 0, 1000000)
		sinceTS := int64(parseBoundedInt(r.URL.Query().Get("filter.timestamp.gte"), 0, 0, 2147483647))
		// Cursor keyset pesan lebih lama (stabil saat pesan baru masuk).
		beforeTS := int64(parseBoundedInt(r.URL.Query().Get("before_ts"), 0, 0, 2147483647))
		beforeID := r.URL.Query().Get("before_id")
		queryArgs := []any{sessName}
		for _, alt := range altIDs {
			queryArgs = append(queryArgs, alt)
		}
		queryArgs = append(queryArgs, sinceTS)
		var totalMsgs int64
		_ = e.cacheDB.QueryRow(`SELECT COUNT(*) FROM messages WHERE session_name = ? AND chat_id IN (`+placeholders+`) AND timestamp >= ? AND COALESCE(deleted_for_me,0) = 0`, queryArgs...).Scan(&totalMsgs)
		cursorClause := ""
		if beforeTS > 0 {
			cursorClause = ` AND (timestamp < ? OR (timestamp = ? AND message_id < ?))`
			queryArgs = append(queryArgs, beforeTS, beforeTS, beforeID)
		}
		queryArgs = append(queryArgs, limit+1, offset)
		rows, err := e.cacheDB.Query(`
			SELECT message_id, from_jid, to_jid, from_me, body, msg_type, media_local_path, media_filename, media_mime, sender_name, sender_phone, quoted_id, quoted_sender, quoted_body, reaction, COALESCE(ack, 1), COALESCE(file_size, 0), COALESCE(duration_s, 0), COALESCE(expires_at, 0), timestamp, COALESCE(is_edited,0), COALESCE(is_revoked,0), COALESCE(is_forwarded,0), COALESCE(forwarding_score,0), pinned_until
			FROM messages
			WHERE session_name = ? AND chat_id IN (`+placeholders+`) AND timestamp >= ? AND COALESCE(deleted_for_me,0) = 0`+cursorClause+`
			ORDER BY timestamp DESC, message_id DESC LIMIT ? OFFSET ?
		`, queryArgs...)
		if err != nil {
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": err.Error()})
			return
		}
		defer rows.Close()
		out := make([]map[string]any, 0)
		for rows.Next() {
			var id, from, to, body, mtype, localPath, fname, mime, sName, sPhone, qID, qSender, qBody, react string
			var fromMe int
			var ack, fsize, durS, expAt, ts, editedI, revokedI, forwardedI, fwdScore int64
			var pinnedUntil sql.NullInt64
			if err := rows.Scan(&id, &from, &to, &fromMe, &body, &mtype, &localPath, &fname, &mime, &sName, &sPhone, &qID, &qSender, &qBody, &react, &ack, &fsize, &durS, &expAt, &ts, &editedI, &revokedI, &forwardedI, &fwdScore, &pinnedUntil); err == nil {
				// Re-resolve frozen sender identity at read time (issue 1+2).
				if fromMe == 0 && from != "" {
					canonFrom, resolvedName, resolvedPhone := e.resolveSenderDisplay(sr, from, sName)
					from, sName, sPhone = canonFrom, resolvedName, resolvedPhone
				}
				if qSender != "" {
					qSender = e.resolveQuotedSender(sr, qSender)
				}
				out = append(out, map[string]any{
					"id":              id,
					"from":            chatID,
					"to":              chatID,
					"senderJid":       from,
					"senderName":      sName,
					"senderPhone":     sPhone,
					"quotedId":        qID,
					"quotedSender":    qSender,
					"quotedBody":      qBody,
					"reaction":        react,
					"fromMe":          fromMe != 0,
					"body":            body,
					"timestamp":       ts,
					"ack":             ack,
					"type":            mtype,
					"mediaRef":        localPath,
					"fileName":        fname,
					"fileSize":        fsize,
					"mimeType":        mime,
					"durationS":       durS,
					"expiresAt":       expAt,
					"isEdited":        editedI != 0,
					"isRevoked":       revokedI != 0,
					"isForwarded":     forwardedI != 0,
					"forwardingScore": fwdScore,
					"pinnedUntil":     pinnedUntil.Int64,
				})
			}
		}
		hasMore := len(out) > limit
		if hasMore {
			out = out[:limit]
		}
		if err := rows.Err(); err != nil {
			writeJSON(w, http.StatusInternalServerError, map[string]string{"error": err.Error()})
			return
		}
		w.Header().Set("X-Total-Count", strconv.FormatInt(totalMsgs, 10))
		w.Header().Set("X-Has-More", strconv.FormatBool(hasMore))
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
	case "poll":
		m := &waE2E.PollCreationMessage{}
		if proto.Unmarshal(raw, m) == nil {
			m.ContextInfo = nil
			return &waE2E.Message{PollCreationMessage: m}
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
	chatStr := e.canonicalChatID(sr, jid.ToNonAD().String())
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

// validateVoiceMeta memeriksa metadata voice note dari klien:
// durasi 0..16 menit, waveform base64 maks 512 byte bernilai 0..100.
// Kind selain voice/audio mengabaikan metadata (0, nil).
func validateVoiceMeta(kind string, durationS int64, waveformB64 string) (uint32, []byte, error) {
	if kind != "voice" && kind != "audio" {
		return 0, nil, nil
	}
	if durationS < 0 || durationS > 16*60 {
		return 0, nil, fmt.Errorf("durationS voice note di luar rentang 0..960")
	}
	if waveformB64 == "" {
		return uint32(durationS), nil, nil
	}
	waveform, err := base64.StdEncoding.DecodeString(waveformB64)
	if err != nil {
		return 0, nil, fmt.Errorf("waveform voice note bukan base64 valid")
	}
	if len(waveform) > 512 {
		return 0, nil, fmt.Errorf("waveform voice note terlalu panjang")
	}
	for _, v := range waveform {
		if v > 100 {
			return 0, nil, fmt.Errorf("nilai waveform voice note melebihi 100")
		}
	}
	return uint32(durationS), waveform, nil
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
		// Voice note: durasi detik + waveform peaks 0..100 (base64),
		// diteruskan ke AudioMessage.seconds / .waveform.
		DurationS int64  `json:"durationS"`
		Waveform  string `json:"waveform"`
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
	// GIF: hanya MP4 dengan GifPlayback. .gif mentah ditolak jujur
	// (belum ada transcoding teruji), bukan dikirim sebagai video rusak.
	if req.Kind == "gif" && (strings.HasSuffix(strings.ToLower(req.Filename), ".gif") ||
		strings.Contains(strings.ToLower(req.Mimetype), "image/gif")) {
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "berkas .gif mentah belum bisa dikirim sebagai GIF (konversi belum tersedia); kirim MP4 sebagai GIF atau .gif sebagai dokumen"})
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
	voiceSeconds, voiceWaveform, err := validateVoiceMeta(req.Kind, req.DurationS, req.Waveform)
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
		stickerMime := mime
		if stickerMime != "image/webp" && stickerMime != "image/png" {
			stickerMime = "image/webp"
		}
		mime = stickerMime
		stkMsg := &waE2E.StickerMessage{
			URL: proto.String(uploaded.URL), DirectPath: proto.String(uploaded.DirectPath),
			MediaKey: uploaded.MediaKey, Mimetype: proto.String(stickerMime),
			FileEncSHA256: uploaded.FileEncSHA256, FileSHA256: uploaded.FileSHA256,
			FileLength:    proto.Uint64(uint64(len(rawBytes))),
			StickerSentTS: proto.Int64(time.Now().Unix()),
		}
		sum := sha256.Sum256(rawBytes)
		var animated, lottie, width, height int
		if err := e.cacheDB.QueryRow(
			`SELECT is_animated, is_lottie, width, height FROM stickers WHERE sha256 = ?`,
			hex.EncodeToString(sum[:])).Scan(&animated, &lottie, &width, &height); err == nil {
			stkMsg.IsAnimated = proto.Bool(animated != 0)
			stkMsg.IsLottie = proto.Bool(lottie != 0)
			if width > 0 {
				stkMsg.Width = proto.Uint32(uint32(width))
			}
			if height > 0 {
				stkMsg.Height = proto.Uint32(uint32(height))
			}
		}
		waMsg = &waE2E.Message{StickerMessage: stkMsg}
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
				Seconds:       proto.Uint32(voiceSeconds),
				Waveform:      voiceWaveform,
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

	chatStr := e.canonicalChatID(sr, jid.ToNonAD().String())
	name := e.resolveChatName(sr, chatStr, "")
	e.saveMessage(sr.name, resp.ID, chatStr, name, chatStr, chatStr, true, extractedMedia{
		msgType:   msgType,
		body:      body,
		mime:      mime,
		filename:  req.Filename,
		durationS: int64(voiceSeconds),
		msgType:   msgType,
		body:      body,
		mime:      mime,
		filename:  req.Filename,
		// Proto kiriman baru wajib tersimpan agar bisa diteruskan asli.
		protoB64: subMessageProtoB64(waMsg),
	}, resp.Timestamp.Unix(), -1, -1, -1, 0)
	_, _ = e.cacheDB.Exec(`UPDATE messages SET media_local_path = ? WHERE session_name = ? AND message_id = ?`, localPath, sr.name, resp.ID)

	if msgType == "sticker" {
		_, _ = e.cacheDB.Exec(`
			INSERT INTO stickers (sha256, session_name, local_path, mimetype, is_favorite, updated_at)
			VALUES (?, ?, ?, ?, 0, ?)
			ON CONFLICT(sha256) DO UPDATE SET local_path = excluded.local_path, updated_at = excluded.updated_at
		`, hashHex, sr.name, localPath, mime, time.Now().Unix())
		e.markStickerSent(sr.name, hashHex, resp.Timestamp.Unix())
		e.broadcastStickersUpdated(sr, stickerSyncResult{Total: 1, Ready: 1}, "sent")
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
