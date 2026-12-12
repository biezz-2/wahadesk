package main

// Sticker synchronisation (issue 5).
//
// WhatsApp/whatsmeow protocol surface used here, and its exact limits:
//   - HistorySync carries RecentStickers and FavoriteStickers metadata for
//     the account. That is the authoritative recent/favourite seed.
//   - App-state mutations IndexFavoriteSticker ("favoriteSticker") and
//     IndexRemoveRecentSticker ("removeRecentSticker") arrive as
//     events.AppState. Index[1] is the base64 SHA-256 of the decrypted
//     sticker file. whatsmeow only dispatches SET mutations as
//     events.AppState, and only emits full-sync app-state events when
//     Client.EmitAppStateEventsOnFullSync is true (set in ensureSession).
//   - A StickerPackMessage in a chat reveals a pack ID; FetchStickerPack
//     then returns the full contents of that known pack.
//   - There is NO whatsmeow/WhatsApp API to enumerate every sticker pack
//     installed on the phone. Packs that were never received, shared, or
//     otherwise revealed to this linked device cannot be listed. The UI
//     states this instead of pretending the pack list is complete.
//
// Persistence: downloaded files live under mediaDir/stickers keyed by
// SHA-256; sticker_library records the per-session recent/favourite
// relation; sticker_packs/sticker_pack_items record known packs;
// sticker_pending keeps the downloadable metadata of stickers whose
// download has not succeeded yet so a later refresh can retry them
// instead of silently dropping them.

import (
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/base64"
	"encoding/hex"
	"fmt"
	"log"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"

	"go.mau.fi/whatsmeow/appstate"
	waE2E "go.mau.fi/whatsmeow/proto/waE2E"
	"go.mau.fi/whatsmeow/proto/waHistorySync"
	"go.mau.fi/whatsmeow/types"
	"go.mau.fi/whatsmeow/types/events"
	"google.golang.org/protobuf/proto"
)

const (
	stickerDownloadConcurrency = 6
	stickerPageDefaultLimit    = 200
	stickerPageMaxLimit        = 500
)

type stickerMeta struct {
	SHA256     string
	Mime       string
	DirectPath string
	URL        string
	MediaKey   []byte
	EncSHA256  []byte
	FileSHA256 []byte
	FileLength uint64
	Width      uint32
	Height     uint32
	IsAnimated bool
	IsLottie   bool
	LastSentTS int64
}

func (m stickerMeta) downloadable() *waE2E.StickerMessage {
	mime := m.Mime
	if mime == "" {
		mime = "image/webp"
	}
	msg := &waE2E.StickerMessage{
		URL:           proto.String(m.URL),
		FileSHA256:    m.FileSHA256,
		FileEncSHA256: m.EncSHA256,
		MediaKey:      m.MediaKey,
		Mimetype:      proto.String(mime),
		DirectPath:    proto.String(m.DirectPath),
		FileLength:    proto.Uint64(m.FileLength),
		IsAnimated:    proto.Bool(m.IsAnimated),
		IsLottie:      proto.Bool(m.IsLottie),
	}
	if m.Width > 0 {
		msg.Width = proto.Uint32(m.Width)
	}
	if m.Height > 0 {
		msg.Height = proto.Uint32(m.Height)
	}
	if m.LastSentTS > 0 {
		msg.StickerSentTS = proto.Int64(m.LastSentTS)
	}
	return msg
}

func (m stickerMeta) protoB64() string {
	raw, err := proto.Marshal(m.downloadable())
	if err != nil {
		return ""
	}
	return base64.StdEncoding.EncodeToString(raw)
}

func stickerMetaFromProtoB64(b64 string) (stickerMeta, error) {
	raw, err := base64.StdEncoding.DecodeString(b64)
	if err != nil {
		return stickerMeta{}, err
	}
	msg := &waE2E.StickerMessage{}
	if err := proto.Unmarshal(raw, msg); err != nil {
		return stickerMeta{}, err
	}
	return stickerMetaFromMessage(msg), nil
}

func hexSHA(b []byte) string {
	if len(b) != sha256.Size {
		return ""
	}
	return hex.EncodeToString(b)
}

func decodeStickerIndexHash(s string) string {
	s = strings.TrimSpace(s)
	if len(s) == 64 {
		if _, err := hex.DecodeString(s); err == nil {
			return strings.ToLower(s)
		}
	}
	for _, enc := range []*base64.Encoding{
		base64.StdEncoding, base64.RawStdEncoding,
		base64.URLEncoding, base64.RawURLEncoding,
	} {
		if raw, err := enc.DecodeString(s); err == nil && len(raw) == sha256.Size {
			return hex.EncodeToString(raw)
		}
	}
	return ""
}

func stickerMetaFromHistory(m *waHistorySync.StickerMetadata) stickerMeta {
	if m == nil {
		return stickerMeta{}
	}
	return stickerMeta{
		SHA256: hexSHA(m.GetFileSHA256()), Mime: m.GetMimetype(),
		DirectPath: m.GetDirectPath(), URL: m.GetURL(), MediaKey: m.GetMediaKey(),
		EncSHA256: m.GetFileEncSHA256(), FileSHA256: m.GetFileSHA256(),
		FileLength: m.GetFileLength(), Width: m.GetWidth(), Height: m.GetHeight(),
		IsLottie: m.GetIsLottie(), LastSentTS: m.GetLastStickerSentTS(),
	}
}

func stickerMetaFromMessage(m *waE2E.StickerMessage) stickerMeta {
	if m == nil {
		return stickerMeta{}
	}
	return stickerMeta{
		SHA256: hexSHA(m.GetFileSHA256()), Mime: m.GetMimetype(),
		DirectPath: m.GetDirectPath(), URL: m.GetURL(), MediaKey: m.GetMediaKey(),
		EncSHA256: m.GetFileEncSHA256(), FileSHA256: m.GetFileSHA256(),
		FileLength: m.GetFileLength(), Width: m.GetWidth(), Height: m.GetHeight(),
		IsAnimated: m.GetIsAnimated(), IsLottie: m.GetIsLottie(),
		LastSentTS: m.GetStickerSentTS(),
	}
}

func stickerMetaFromPackItem(item *types.StickerPackItem, pack *types.StickerPack) stickerMeta {
	if item == nil {
		return stickerMeta{}
	}
	meta := stickerMeta{
		SHA256: hexSHA(item.FileHash), Mime: item.MimeType,
		DirectPath: item.DirectPath, URL: item.URL, MediaKey: item.MediaKey,
		EncSHA256: item.EncFileHash, FileSHA256: item.FileHash,
		Width: uint32(item.Width), Height: uint32(item.Height),
	}
	if item.FileSize > 0 {
		meta.FileLength = uint64(item.FileSize)
	}
	if pack != nil {
		meta.IsAnimated = pack.Animated != 0
		meta.IsLottie = pack.Lottie != 0
	}
	return meta
}

type stickerIngest struct {
	Meta        stickerMeta
	Recent      bool
	Favorite    bool
	FavoriteSet bool
	PackID      string
	PackPos     int
	Source      string
}

type stickerSyncResult struct {
	Total  int      `json:"total"`
	Ready  int      `json:"ready"`
	Failed int      `json:"failed"`
	Errors []string `json:"errors,omitempty"`
}

func (res *stickerSyncResult) addError(err error) {
	res.Failed++
	if err != nil && len(res.Errors) < 5 {
		res.Errors = append(res.Errors, err.Error())
	}
}

func ensureStickerSchema(db *sql.DB) error {
	stmts := []string{
		`CREATE TABLE IF NOT EXISTS stickers (
			sha256 TEXT PRIMARY KEY NOT NULL,
			session_name TEXT NOT NULL DEFAULT '',
			local_path TEXT NOT NULL DEFAULT '',
			mimetype TEXT NOT NULL DEFAULT 'image/webp',
			is_favorite INTEGER NOT NULL DEFAULT 0,
			updated_at INTEGER NOT NULL DEFAULT 0,
			is_animated INTEGER NOT NULL DEFAULT 0,
			is_lottie INTEGER NOT NULL DEFAULT 0,
			width INTEGER NOT NULL DEFAULT 0,
			height INTEGER NOT NULL DEFAULT 0
		)`,
		`ALTER TABLE stickers ADD COLUMN is_animated INTEGER NOT NULL DEFAULT 0`,
		`ALTER TABLE stickers ADD COLUMN is_lottie INTEGER NOT NULL DEFAULT 0`,
		`ALTER TABLE stickers ADD COLUMN width INTEGER NOT NULL DEFAULT 0`,
		`ALTER TABLE stickers ADD COLUMN height INTEGER NOT NULL DEFAULT 0`,
		`CREATE TABLE IF NOT EXISTS sticker_library (
			session_name TEXT NOT NULL, sha256 TEXT NOT NULL,
			is_recent INTEGER NOT NULL DEFAULT 0,
			is_favorite INTEGER NOT NULL DEFAULT 0,
			last_sent_ts INTEGER NOT NULL DEFAULT 0,
			source TEXT NOT NULL DEFAULT '',
			updated_at INTEGER NOT NULL DEFAULT 0,
			PRIMARY KEY (session_name, sha256)
		)`,
		`CREATE TABLE IF NOT EXISTS sticker_packs (
			session_name TEXT NOT NULL, pack_id TEXT NOT NULL,
			name TEXT NOT NULL DEFAULT '', publisher TEXT NOT NULL DEFAULT '',
			description TEXT NOT NULL DEFAULT '',
			state TEXT NOT NULL DEFAULT 'discovered',
			last_error TEXT NOT NULL DEFAULT '',
			updated_at INTEGER NOT NULL DEFAULT 0,
			PRIMARY KEY (session_name, pack_id)
		)`,
		`CREATE TABLE IF NOT EXISTS sticker_pack_items (
			session_name TEXT NOT NULL, pack_id TEXT NOT NULL,
			sha256 TEXT NOT NULL, position INTEGER NOT NULL DEFAULT 0,
			PRIMARY KEY (session_name, pack_id, sha256)
		)`,
		`CREATE TABLE IF NOT EXISTS sticker_pending (
			session_name TEXT NOT NULL, sha256 TEXT NOT NULL,
			proto_b64 TEXT NOT NULL DEFAULT '',
			attempts INTEGER NOT NULL DEFAULT 0,
			last_error TEXT NOT NULL DEFAULT '',
			updated_at INTEGER NOT NULL DEFAULT 0,
			PRIMARY KEY (session_name, sha256)
		)`,
		`CREATE INDEX IF NOT EXISTS idx_sticker_library_session ON sticker_library(session_name, is_recent DESC, last_sent_ts DESC)`,
		`CREATE INDEX IF NOT EXISTS idx_sticker_pack_items_session ON sticker_pack_items(session_name, pack_id, position)`,
	}
	for _, stmt := range stmts {
		_, _ = db.Exec(stmt)
	}
	// Legacy rows were all written is_favorite=1 regardless of truth, so
	// they migrate to recent/seen only; real favourites are restored by
	// the next HistorySync/app-state sync. Idempotent.
	_, err := db.Exec(`
		INSERT OR IGNORE INTO sticker_library
			(session_name, sha256, is_recent, is_favorite, last_sent_ts, source, updated_at)
		SELECT session_name, sha256, 1, 0, updated_at, 'legacy', updated_at
		FROM stickers WHERE session_name != ''`)
	return err
}

func (e *Engine) ensureLibraryRow(session, sha string) {
	if session == "" || sha == "" {
		return
	}
	_, _ = e.cacheDB.Exec(`
		INSERT OR IGNORE INTO sticker_library (session_name, sha256, updated_at)
		VALUES (?, ?, ?)`, session, sha, time.Now().Unix())
}

func (e *Engine) applyLibraryRelation(session string, ing stickerIngest) {
	sha := ing.Meta.SHA256
	if session == "" || sha == "" {
		return
	}
	e.ensureLibraryRow(session, sha)
	now := time.Now().Unix()
	if ing.Recent {
		_, _ = e.cacheDB.Exec(`
			UPDATE sticker_library
			SET is_recent = 1, last_sent_ts = MAX(last_sent_ts, ?),
			    source = CASE WHEN ? != '' THEN ? ELSE source END, updated_at = ?
			WHERE session_name = ? AND sha256 = ?`,
			ing.Meta.LastSentTS, ing.Source, ing.Source, now, session, sha)
	}
	if ing.FavoriteSet {
		fav := 0
		if ing.Favorite {
			fav = 1
		}
		_, _ = e.cacheDB.Exec(`
			UPDATE sticker_library
			SET is_favorite = ?,
			    source = CASE WHEN ? != '' THEN ? ELSE source END, updated_at = ?
			WHERE session_name = ? AND sha256 = ?`,
			fav, ing.Source, ing.Source, now, session, sha)
	} else if ing.Favorite {
		_, _ = e.cacheDB.Exec(`
			UPDATE sticker_library SET is_favorite = 1, updated_at = ?
			WHERE session_name = ? AND sha256 = ?`, now, session, sha)
	}
	if ing.PackID != "" {
		_, _ = e.cacheDB.Exec(`
			INSERT INTO sticker_pack_items (session_name, pack_id, sha256, position)
			VALUES (?, ?, ?, ?)
			ON CONFLICT(session_name, pack_id, sha256)
			DO UPDATE SET position = excluded.position`,
			session, ing.PackID, sha, ing.PackPos)
	}
	if !ing.Recent && !ing.FavoriteSet && ing.Source != "" {
		_, _ = e.cacheDB.Exec(`
			UPDATE sticker_library
			SET source = CASE WHEN source = '' THEN ? ELSE source END, updated_at = ?
			WHERE session_name = ? AND sha256 = ?`,
			ing.Source, now, session, sha)
	}
}

func (e *Engine) stickerFileReady(sha string) bool {
	if sha == "" {
		return false
	}
	var localPath string
	err := e.cacheDB.QueryRow(
		`SELECT local_path FROM stickers WHERE sha256 = ?`, sha).Scan(&localPath)
	if err != nil || localPath == "" {
		return false
	}
	info, err := os.Stat(localPath)
	return err == nil && info.Size() > 0
}

func (e *Engine) stickerLocalPath(sha string) string {
	if sha == "" || !e.stickerFileReady(sha) {
		return ""
	}
	var localPath string
	if err := e.cacheDB.QueryRow(
		`SELECT local_path FROM stickers WHERE sha256 = ?`, sha).Scan(&localPath); err != nil {
		return ""
	}
	return localPath
}

func (e *Engine) savePending(session string, meta stickerMeta) {
	if session == "" || meta.SHA256 == "" {
		return
	}
	_, _ = e.cacheDB.Exec(`
		INSERT INTO sticker_pending (session_name, sha256, proto_b64, updated_at)
		VALUES (?, ?, ?, ?)
		ON CONFLICT(session_name, sha256) DO UPDATE SET
			proto_b64 = CASE WHEN excluded.proto_b64 != '' THEN excluded.proto_b64 ELSE sticker_pending.proto_b64 END,
			updated_at = excluded.updated_at`,
		session, meta.SHA256, meta.protoB64(), time.Now().Unix())
}

func (e *Engine) markPendingFailed(session, sha string, err error) {
	if session == "" || sha == "" {
		return
	}
	msg := ""
	if err != nil {
		msg = err.Error()
	}
	_, _ = e.cacheDB.Exec(`
		UPDATE sticker_pending
		SET attempts = attempts + 1, last_error = ?, updated_at = ?
		WHERE session_name = ? AND sha256 = ?`,
		msg, time.Now().Unix(), session, sha)
}

func (e *Engine) storeStickerBytes(r *SessionRunner, ing stickerIngest, data []byte) (string, error) {
	if len(data) == 0 {
		return "", fmt.Errorf("sticker download returned no bytes")
	}
	if len(data) > maxMediaBytes {
		return "", fmt.Errorf("sticker exceeds 25 MB limit")
	}
	sum := sha256.Sum256(data)
	sha := hex.EncodeToString(sum[:])
	if ing.Meta.SHA256 != "" && ing.Meta.SHA256 != sha {
		return "", fmt.Errorf("sticker hash mismatch: metadata %s, downloaded %s", ing.Meta.SHA256, sha)
	}
	mime := ing.Meta.Mime
	if mime == "" {
		mime = "image/webp"
	}
	dir := filepath.Join(e.mediaDir, "stickers")
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return "", err
	}
	localPath := filepath.Join(dir, sha+extForMime(mime, "sticker.webp"))
	if info, err := os.Stat(localPath); err != nil || info.Size() == 0 {
		tmp := localPath + ".tmp"
		if err := os.WriteFile(tmp, data, 0o600); err != nil {
			return "", err
		}
		if err := os.Rename(tmp, localPath); err != nil {
			_ = os.Remove(tmp)
			return "", err
		}
	}
	now := time.Now().Unix()
	animated, lottie := 0, 0
	if ing.Meta.IsAnimated {
		animated = 1
	}
	if ing.Meta.IsLottie {
		lottie = 1
	}
	_, err := e.cacheDB.Exec(`
		INSERT INTO stickers (sha256, session_name, local_path, mimetype, is_favorite, updated_at, is_animated, is_lottie, width, height)
		VALUES (?, ?, ?, ?, 0, ?, ?, ?, ?, ?)
		ON CONFLICT(sha256) DO UPDATE SET
			local_path = excluded.local_path, mimetype = excluded.mimetype,
			updated_at = excluded.updated_at,
			is_animated = MAX(stickers.is_animated, excluded.is_animated),
			is_lottie = MAX(stickers.is_lottie, excluded.is_lottie),
			width = CASE WHEN excluded.width > 0 THEN excluded.width ELSE stickers.width END,
			height = CASE WHEN excluded.height > 0 THEN excluded.height ELSE stickers.height END`,
		sha, r.name, localPath, mime, now, animated, lottie, ing.Meta.Width, ing.Meta.Height)
	if err != nil {
		return "", err
	}
	ing.Meta.SHA256 = sha
	e.applyLibraryRelation(r.name, ing)
	_, _ = e.cacheDB.Exec(
		`DELETE FROM sticker_pending WHERE session_name = ? AND sha256 = ?`, r.name, sha)
	return sha, nil
}

func (e *Engine) downloadSticker(ctx context.Context, r *SessionRunner, meta stickerMeta) ([]byte, error) {
	if e.stickerDownload != nil {
		return e.stickerDownload(ctx, r, meta.downloadable())
	}
	if r == nil || r.client == nil {
		return nil, fmt.Errorf("whatsapp client not available")
	}
	return r.client.Download(ctx, meta.downloadable())
}

// ingestStickers dedupes by hash, records relations + pending metadata
// first, then downloads what is missing with bounded concurrency.
// There is no count cap.
func (e *Engine) ingestStickers(ctx context.Context, r *SessionRunner, batch []stickerIngest) stickerSyncResult {
	merged := make(map[string]*stickerIngest, len(batch))
	order := make([]string, 0, len(batch))
	for _, ing := range batch {
		key := ing.Meta.SHA256
		if key == "" {
			key = ing.Meta.DirectPath
		}
		if key == "" {
			key = ing.Meta.URL
		}
		if key == "" {
			continue
		}
		if existing, ok := merged[key]; ok {
			existing.Recent = existing.Recent || ing.Recent
			if ing.FavoriteSet {
				existing.FavoriteSet = true
				existing.Favorite = ing.Favorite
			} else if ing.Favorite {
				existing.Favorite = true
			}
			if existing.PackID == "" {
				existing.PackID = ing.PackID
				existing.PackPos = ing.PackPos
			}
			if ing.Meta.LastSentTS > existing.Meta.LastSentTS {
				existing.Meta.LastSentTS = ing.Meta.LastSentTS
			}
			if existing.Meta.DirectPath == "" {
				existing.Meta.DirectPath = ing.Meta.DirectPath
				existing.Meta.MediaKey = ing.Meta.MediaKey
				existing.Meta.EncSHA256 = ing.Meta.EncSHA256
				existing.Meta.URL = ing.Meta.URL
			}
			continue
		}
		copyIng := ing
		merged[key] = &copyIng
		order = append(order, key)
	}
	result := stickerSyncResult{Total: len(order)}
	var todo []*stickerIngest
	for _, key := range order {
		ing := merged[key]
		if ing.Meta.SHA256 != "" {
			e.applyLibraryRelation(r.name, *ing)
			if e.stickerFileReady(ing.Meta.SHA256) {
				_, _ = e.cacheDB.Exec(
					`DELETE FROM sticker_pending WHERE session_name = ? AND sha256 = ?`,
					r.name, ing.Meta.SHA256)
				result.Ready++
				continue
			}
			e.savePending(r.name, ing.Meta)
		}
		if ing.Meta.DirectPath == "" && ing.Meta.URL == "" {
			err := fmt.Errorf("sticker metadata has no direct path")
			e.markPendingFailed(r.name, ing.Meta.SHA256, err)
			result.addError(err)
			continue
		}
		todo = append(todo, ing)
	}
	sem := make(chan struct{}, stickerDownloadConcurrency)
	var wg sync.WaitGroup
	var mu sync.Mutex
	for _, ing := range todo {
		wg.Add(1)
		go func(ing *stickerIngest) {
			defer wg.Done()
			sem <- struct{}{}
			defer func() { <-sem }()
			dlCtx, cancel := context.WithTimeout(ctx, 30*time.Second)
			defer cancel()
			data, err := e.downloadSticker(dlCtx, r, ing.Meta)
			if err == nil {
				_, err = e.storeStickerBytes(r, *ing, data)
			}
			mu.Lock()
			defer mu.Unlock()
			if err != nil {
				e.markPendingFailed(r.name, ing.Meta.SHA256, err)
				result.addError(err)
			} else {
				result.Ready++
			}
		}(ing)
	}
	wg.Wait()
	return result
}

func (e *Engine) broadcastStickersUpdated(r *SessionRunner, result stickerSyncResult, note string) {
	counts := e.stickerCounts(r.name)
	e.broadcast(wsEnvelope{
		ID:      fmt.Sprintf("stickers-%s-%d", r.name, time.Now().UnixNano()),
		Event:   "stickers.updated",
		Session: r.name,
		Payload: map[string]any{
			"total": counts.Total, "recent": counts.Recent,
			"favorite": counts.Favorite, "packs": counts.Packs,
			"failed": counts.Failed, "pending": counts.Pending,
			"ready": result.Ready, "batchFail": result.Failed, "note": note,
		},
	})
}

func (e *Engine) ingestHistoryStickers(r *SessionRunner, recent, favorite []*waHistorySync.StickerMetadata) {
	batch := make([]stickerIngest, 0, len(recent)+len(favorite))
	for _, m := range recent {
		batch = append(batch, stickerIngest{
			Meta: stickerMetaFromHistory(m), Recent: true, Source: "history-recent",
		})
	}
	for _, m := range favorite {
		batch = append(batch, stickerIngest{
			Meta: stickerMetaFromHistory(m), Favorite: true, FavoriteSet: true, Source: "history-favorite",
		})
	}
	if len(batch) == 0 {
		return
	}
	go func() {
		result := e.ingestStickers(context.Background(), r, batch)
		log.Printf("[%s] sticker history sync: recent=%d favorite=%d ready=%d failed=%d",
			r.name, len(recent), len(favorite), result.Ready, result.Failed)
		e.broadcastStickersUpdated(r, result, "history")
	}()
}

func (e *Engine) handleStickerAppState(r *SessionRunner, evt *events.AppState) bool {
	if evt == nil || len(evt.Index) == 0 {
		return false
	}
	switch evt.Index[0] {
	case appstate.IndexFavoriteSticker:
		if len(evt.Index) < 2 || evt.SyncActionValue == nil {
			return true
		}
		sha := decodeStickerIndexHash(evt.Index[1])
		action := evt.GetStickerAction()
		if sha == "" || action == nil {
			log.Printf("[%s] favoriteSticker app-state without usable hash/action; ignored", r.name)
			return true
		}
		meta := stickerMeta{
			SHA256: sha, Mime: action.GetMimetype(),
			DirectPath: action.GetDirectPath(), URL: action.GetURL(),
			MediaKey: action.GetMediaKey(), EncSHA256: action.GetFileEncSHA256(),
			FileLength: action.GetFileLength(), Width: action.GetWidth(),
			Height: action.GetHeight(), IsLottie: action.GetIsLottie(),
		}
		if raw, err := hex.DecodeString(sha); err == nil {
			meta.FileSHA256 = raw
		}
		ing := stickerIngest{
			Meta: meta, Favorite: action.GetIsFavorite(), FavoriteSet: true, Source: "appstate-favorite",
		}
		if !action.GetIsFavorite() {
			e.applyLibraryRelation(r.name, ing)
			e.broadcastStickersUpdated(r, stickerSyncResult{}, "appstate-unfavorite")
			return true
		}
		go func() {
			result := e.ingestStickers(context.Background(), r, []stickerIngest{ing})
			e.broadcastStickersUpdated(r, result, "appstate-favorite")
		}()
		return true
	case appstate.IndexRemoveRecentSticker:
		if len(evt.Index) < 2 {
			return true
		}
		sha := decodeStickerIndexHash(evt.Index[1])
		if sha == "" {
			return true
		}
		var guardTS int64
		if evt.SyncActionValue != nil {
			if act := evt.GetRemoveRecentStickerAction(); act != nil {
				guardTS = act.GetLastStickerSentTS()
			}
		}
		e.ensureLibraryRow(r.name, sha)
		if guardTS > 0 {
			_, _ = e.cacheDB.Exec(`
				UPDATE sticker_library SET is_recent = 0, updated_at = ?
				WHERE session_name = ? AND sha256 = ? AND last_sent_ts <= ?`,
				time.Now().Unix(), r.name, sha, guardTS)
		} else {
			_, _ = e.cacheDB.Exec(`
				UPDATE sticker_library SET is_recent = 0, updated_at = ?
				WHERE session_name = ? AND sha256 = ?`,
				time.Now().Unix(), r.name, sha)
		}
		e.broadcastStickersUpdated(r, stickerSyncResult{}, "appstate-remove-recent")
		return true
	}
	return false
}

func (e *Engine) recordPackDiscovery(session, packID, name, publisher, description string) {
	if session == "" || packID == "" {
		return
	}
	_, _ = e.cacheDB.Exec(`
		INSERT INTO sticker_packs (session_name, pack_id, name, publisher, description, state, updated_at)
		VALUES (?, ?, ?, ?, ?, 'discovered', ?)
		ON CONFLICT(session_name, pack_id) DO UPDATE SET
			name = CASE WHEN excluded.name != '' THEN excluded.name ELSE sticker_packs.name END,
			publisher = CASE WHEN excluded.publisher != '' THEN excluded.publisher ELSE sticker_packs.publisher END,
			description = CASE WHEN excluded.description != '' THEN excluded.description ELSE sticker_packs.description END,
			updated_at = excluded.updated_at`,
		session, packID, name, publisher, description, time.Now().Unix())
}

func (e *Engine) fetchPack(ctx context.Context, r *SessionRunner, packID string) (*types.StickerPack, error) {
	if e.fetchStickerPack != nil {
		return e.fetchStickerPack(ctx, r, packID)
	}
	if r == nil || r.client == nil {
		return nil, fmt.Errorf("whatsapp client not available")
	}
	return r.client.FetchStickerPack(ctx, packID)
}

func (e *Engine) fetchAndIngestPack(ctx context.Context, r *SessionRunner, packID string) (stickerSyncResult, error) {
	e.recordPackDiscovery(r.name, packID, "", "", "")
	fetchCtx, cancel := context.WithTimeout(ctx, 30*time.Second)
	pack, err := e.fetchPack(fetchCtx, r, packID)
	cancel()
	if err == nil && pack == nil {
		err = fmt.Errorf("sticker pack fetch returned no pack")
	}
	if err != nil {
		_, _ = e.cacheDB.Exec(`
			UPDATE sticker_packs SET state = 'failed', last_error = ?, updated_at = ?
			WHERE session_name = ? AND pack_id = ?`,
			err.Error(), time.Now().Unix(), r.name, packID)
		return stickerSyncResult{}, err
	}
	_, _ = e.cacheDB.Exec(`
		UPDATE sticker_packs
		SET name = CASE WHEN ? != '' THEN ? ELSE name END,
		    publisher = CASE WHEN ? != '' THEN ? ELSE publisher END,
		    description = CASE WHEN ? != '' THEN ? ELSE description END,
		    state = 'fetching', last_error = '', updated_at = ?
		WHERE session_name = ? AND pack_id = ?`,
		pack.Name, pack.Name, pack.Publisher, pack.Publisher,
		pack.Description, pack.Description, time.Now().Unix(), r.name, packID)
	batch := make([]stickerIngest, 0, len(pack.Stickers))
	for i, item := range pack.Stickers {
		batch = append(batch, stickerIngest{
			Meta:   stickerMetaFromPackItem(item, pack),
			PackID: packID, PackPos: i, Source: "pack",
		})
	}
	result := e.ingestStickers(ctx, r, batch)
	state := "ready"
	lastErr := ""
	if result.Failed > 0 && result.Ready > 0 {
		state = "partial"
	} else if result.Failed > 0 {
		state = "failed"
	}
	if len(result.Errors) > 0 {
		lastErr = result.Errors[0]
	}
	_, _ = e.cacheDB.Exec(`
		UPDATE sticker_packs SET state = ?, last_error = ?, updated_at = ?
		WHERE session_name = ? AND pack_id = ?`,
		state, lastErr, time.Now().Unix(), r.name, packID)
	return result, nil
}

func (e *Engine) discoverPackAsync(r *SessionRunner, packID, name, publisher, description string) {
	if packID == "" {
		return
	}
	e.recordPackDiscovery(r.name, packID, name, publisher, description)
	go func() {
		result, err := e.fetchAndIngestPack(context.Background(), r, packID)
		if err != nil {
			log.Printf("[%s] sticker pack fetch failed: %v", r.name, err)
			e.broadcastStickersUpdated(r, stickerSyncResult{Failed: 1, Errors: []string{err.Error()}}, "pack-fetch-failed")
			return
		}
		log.Printf("[%s] sticker pack synced: total=%d ready=%d failed=%d",
			r.name, result.Total, result.Ready, result.Failed)
		e.broadcastStickersUpdated(r, result, "pack")
	}()
}

func (e *Engine) retryPendingStickers(ctx context.Context, r *SessionRunner) stickerSyncResult {
	rows, err := e.cacheDB.Query(`
		SELECT sha256, proto_b64 FROM sticker_pending WHERE session_name = ?`, r.name)
	if err != nil {
		return stickerSyncResult{Failed: 1, Errors: []string{err.Error()}}
	}
	type pendingRow struct{ sha, proto string }
	var pending []pendingRow
	for rows.Next() {
		var row pendingRow
		if rows.Scan(&row.sha, &row.proto) == nil {
			pending = append(pending, row)
		}
	}
	rows.Close()
	batch := make([]stickerIngest, 0, len(pending))
	for _, row := range pending {
		meta, err := stickerMetaFromProtoB64(row.proto)
		if err != nil || meta.DirectPath == "" {
			e.markPendingFailed(r.name, row.sha, fmt.Errorf("cached sticker metadata is unusable"))
			continue
		}
		if meta.SHA256 == "" {
			meta.SHA256 = row.sha
		}
		batch = append(batch, stickerIngest{Meta: meta, Source: "retry"})
	}
	if len(batch) == 0 {
		return stickerSyncResult{}
	}
	return e.ingestStickers(ctx, r, batch)
}

func (e *Engine) refreshStickersAsync(r *SessionRunner) bool {
	e.stickerRefreshMu.Lock()
	if e.stickerRefreshing == nil {
		e.stickerRefreshing = make(map[string]bool)
	}
	if e.stickerRefreshing[r.name] {
		e.stickerRefreshMu.Unlock()
		return false
	}
	e.stickerRefreshing[r.name] = true
	e.stickerRefreshMu.Unlock()
	go func() {
		defer func() {
			e.stickerRefreshMu.Lock()
			delete(e.stickerRefreshing, r.name)
			e.stickerRefreshMu.Unlock()
		}()
		ctx := context.Background()
		total := e.retryPendingStickers(ctx, r)
		rows, err := e.cacheDB.Query(
			`SELECT pack_id FROM sticker_packs WHERE session_name = ? ORDER BY updated_at DESC`, r.name)
		var packIDs []string
		if err == nil {
			for rows.Next() {
				var id string
				if rows.Scan(&id) == nil && id != "" {
					packIDs = append(packIDs, id)
				}
			}
			rows.Close()
		}
		for _, packID := range packIDs {
			result, err := e.fetchAndIngestPack(ctx, r, packID)
			total.Total += result.Total
			total.Ready += result.Ready
			total.Failed += result.Failed
			if err != nil {
				total.Failed++
				if len(total.Errors) < 5 {
					total.Errors = append(total.Errors, err.Error())
				}
			}
		}
		retry := e.retryPendingStickers(ctx, r)
		total.Ready += retry.Ready
		log.Printf("[%s] sticker refresh done: ready=%d failed=%d packs=%d",
			r.name, total.Ready, total.Failed, len(packIDs))
		e.broadcastStickersUpdated(r, total, "refresh")
	}()
	return true
}

type stickerCounts struct {
	Total     int `json:"total"`
	Recent    int `json:"recent"`
	Favorite  int `json:"favorite"`
	Packs     int `json:"packs"`
	PackItems int `json:"packItems"`
	Failed    int `json:"failed"`
	Pending   int `json:"pending"`
}

func (e *Engine) stickerCounts(session string) stickerCounts {
	var c stickerCounts
	_ = e.cacheDB.QueryRow(`
		SELECT COUNT(*), COALESCE(SUM(is_recent), 0), COALESCE(SUM(is_favorite), 0)
		FROM sticker_library WHERE session_name = ?`, session).
		Scan(&c.Total, &c.Recent, &c.Favorite)
	_ = e.cacheDB.QueryRow(
		`SELECT COUNT(*) FROM sticker_packs WHERE session_name = ?`, session).Scan(&c.Packs)
	_ = e.cacheDB.QueryRow(
		`SELECT COUNT(DISTINCT sha256) FROM sticker_pack_items WHERE session_name = ?`, session).Scan(&c.PackItems)
	_ = e.cacheDB.QueryRow(`
		SELECT COALESCE(SUM(CASE WHEN attempts > 0 THEN 1 ELSE 0 END), 0),
		       COALESCE(SUM(CASE WHEN attempts = 0 THEN 1 ELSE 0 END), 0)
		FROM sticker_pending WHERE session_name = ?`, session).Scan(&c.Failed, &c.Pending)
	return c
}

type stickerListItem struct {
	SHA256     string   `json:"sha256"`
	LocalPath  string   `json:"localPath"`
	Mimetype   string   `json:"mimetype"`
	IsFavorite bool     `json:"isFavorite"`
	IsRecent   bool     `json:"isRecent"`
	LastSentTS int64    `json:"lastSentTs"`
	Source     string   `json:"source"`
	PackIDs    []string `json:"packIds"`
	IsAnimated bool     `json:"isAnimated"`
	IsLottie   bool     `json:"isLottie"`
	Width      int      `json:"width"`
	Height     int      `json:"height"`
	State      string   `json:"state"`
	Error      string   `json:"error,omitempty"`
	UpdatedAt  int64    `json:"updatedAt"`
}

type stickerPackInfo struct {
	PackID       string   `json:"packId"`
	Name         string   `json:"name"`
	Publisher    string   `json:"publisher"`
	Description  string   `json:"description"`
	State        string   `json:"state"`
	Error        string   `json:"error,omitempty"`
	StickerCount int      `json:"stickerCount"`
	ReadyCount   int      `json:"readyCount"`
	FailedCount  int      `json:"failedCount"`
	StickerSHAs  []string `json:"stickerSha256s"`
	UpdatedAt    int64    `json:"updatedAt"`
}

func (e *Engine) listStickerPacks(session string) []stickerPackInfo {
	rows, err := e.cacheDB.Query(`
		SELECT pack_id, name, publisher, description, state, last_error, updated_at
		FROM sticker_packs WHERE session_name = ?
		ORDER BY name COLLATE NOCASE, updated_at DESC`, session)
	if err != nil {
		return []stickerPackInfo{}
	}
	packs := []stickerPackInfo{}
	for rows.Next() {
		var p stickerPackInfo
		if rows.Scan(&p.PackID, &p.Name, &p.Publisher, &p.Description,
			&p.State, &p.Error, &p.UpdatedAt) == nil {
			p.StickerSHAs = []string{}
			packs = append(packs, p)
		}
	}
	rows.Close()
	for i := range packs {
		itemRows, err := e.cacheDB.Query(`
			SELECT pi.sha256, COALESCE(s.local_path, ''),
			       CASE WHEN pd.sha256 IS NOT NULL AND pd.attempts > 0 THEN 1 ELSE 0 END
			FROM sticker_pack_items pi
			LEFT JOIN stickers s ON s.sha256 = pi.sha256
			LEFT JOIN sticker_pending pd
				ON pd.session_name = pi.session_name AND pd.sha256 = pi.sha256
			WHERE pi.session_name = ? AND pi.pack_id = ?
			ORDER BY pi.position, pi.sha256`, session, packs[i].PackID)
		if err != nil {
			continue
		}
		for itemRows.Next() {
			var sha, localPath string
			var failed int
			if itemRows.Scan(&sha, &localPath, &failed) == nil {
				packs[i].StickerSHAs = append(packs[i].StickerSHAs, sha)
				// No DB query while rows are open (single-conn cache DB).
				ready := false
				if localPath != "" {
					if info, err := os.Stat(localPath); err == nil && info.Size() > 0 {
						ready = true
					}
				}
				if ready {
					packs[i].ReadyCount++
				} else if failed != 0 {
					packs[i].FailedCount++
				}
			}
		}
		itemRows.Close()
		packs[i].StickerCount = len(packs[i].StickerSHAs)
	}
	return packs
}

func (e *Engine) handleListStickers(w http.ResponseWriter, r *http.Request, sr *SessionRunner) {
	if r.Method != http.MethodGet {
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return
	}
	q := r.URL.Query()
	limit := stickerPageDefaultLimit
	if v, err := strconv.Atoi(q.Get("limit")); err == nil && v > 0 {
		limit = v
	}
	if limit > stickerPageMaxLimit {
		limit = stickerPageMaxLimit
	}
	offset := 0
	if v, err := strconv.Atoi(q.Get("offset")); err == nil && v > 0 {
		offset = v
	}
	category := strings.ToLower(strings.TrimSpace(q.Get("category")))
	packID := strings.TrimSpace(q.Get("packId"))
	where := "l.session_name = ?"
	args := []any{sr.name}
	switch category {
	case "", "all":
	case "recent":
		where += " AND l.is_recent = 1"
	case "favorite", "favourite":
		where += " AND l.is_favorite = 1"
	case "pack":
		where += " AND EXISTS (SELECT 1 FROM sticker_pack_items pi WHERE pi.session_name = l.session_name AND pi.sha256 = l.sha256"
		if packID != "" {
			where += " AND pi.pack_id = ?"
			args = append(args, packID)
		}
		where += ")"
	default:
		writeJSON(w, http.StatusBadRequest, map[string]string{"error": "unknown sticker category"})
		return
	}
	if packID != "" && category != "pack" {
		where += " AND EXISTS (SELECT 1 FROM sticker_pack_items pi WHERE pi.session_name = l.session_name AND pi.sha256 = l.sha256 AND pi.pack_id = ?)"
		args = append(args, packID)
	}
	var total int
	if err := e.cacheDB.QueryRow(
		`SELECT COUNT(*) FROM sticker_library l WHERE `+where, args...).Scan(&total); err != nil {
		writeJSON(w, http.StatusInternalServerError, map[string]string{"error": err.Error()})
		return
	}
	rows, err := e.cacheDB.Query(`
		SELECT l.sha256, COALESCE(s.local_path, ''), COALESCE(s.mimetype, 'image/webp'),
		       l.is_favorite, l.is_recent, l.last_sent_ts, l.source,
		       COALESCE(s.is_animated, 0), COALESCE(s.is_lottie, 0),
		       COALESCE(s.width, 0), COALESCE(s.height, 0),
		       COALESCE(pd.attempts, -1), COALESCE(pd.last_error, ''), l.updated_at
		FROM sticker_library l
		LEFT JOIN stickers s ON s.sha256 = l.sha256
		LEFT JOIN sticker_pending pd
			ON pd.session_name = l.session_name AND pd.sha256 = l.sha256
		WHERE `+where+`
		ORDER BY l.is_recent DESC, l.last_sent_ts DESC, l.is_favorite DESC,
		         l.updated_at DESC, l.sha256
		LIMIT ? OFFSET ?`, append(args, limit, offset)...)
	if err != nil {
		writeJSON(w, http.StatusInternalServerError, map[string]string{"error": err.Error()})
		return
	}
	items := []stickerListItem{}
	for rows.Next() {
		var item stickerListItem
		var fav, recent, animated, lottie, attempts int
		if err := rows.Scan(&item.SHA256, &item.LocalPath, &item.Mimetype,
			&fav, &recent, &item.LastSentTS, &item.Source,
			&animated, &lottie, &item.Width, &item.Height,
			&attempts, &item.Error, &item.UpdatedAt); err != nil {
			continue
		}
		item.IsFavorite = fav != 0
		item.IsRecent = recent != 0
		item.IsAnimated = animated != 0
		item.IsLottie = lottie != 0
		item.PackIDs = []string{}
		fileReady := false
		if item.LocalPath != "" {
			if info, err := os.Stat(item.LocalPath); err == nil && info.Size() > 0 {
				fileReady = true
			}
		}
		switch {
		case fileReady:
			item.State = "ready"
			item.Error = ""
		case attempts > 0:
			item.State = "failed"
			item.LocalPath = ""
		default:
			item.State = "pending"
			item.LocalPath = ""
		}
		items = append(items, item)
	}
	rows.Close()
	if len(items) > 0 {
		placeholders := make([]string, len(items))
		packArgs := []any{sr.name}
		indexBySHA := make(map[string]int, len(items))
		for i, item := range items {
			placeholders[i] = "?"
			packArgs = append(packArgs, item.SHA256)
			indexBySHA[item.SHA256] = i
		}
		packRows, err := e.cacheDB.Query(`
			SELECT sha256, pack_id FROM sticker_pack_items
			WHERE session_name = ? AND sha256 IN (`+strings.Join(placeholders, ",")+`)
			ORDER BY pack_id`, packArgs...)
		if err == nil {
			for packRows.Next() {
				var sha, pid string
				if packRows.Scan(&sha, &pid) == nil {
					if idx, ok := indexBySHA[sha]; ok {
						items[idx].PackIDs = append(items[idx].PackIDs, pid)
					}
				}
			}
			packRows.Close()
		}
	}
	packs := []stickerPackInfo{}
	if offset == 0 {
		packs = e.listStickerPacks(sr.name)
	}
	writeJSON(w, http.StatusOK, map[string]any{
		"items": items, "packs": packs, "total": total,
		"limit": limit, "offset": offset,
		"hasMore": offset+len(items) < total,
		"counts":  e.stickerCounts(sr.name),
	})
}

func (e *Engine) handleRefreshStickers(w http.ResponseWriter, r *http.Request, sr *SessionRunner) {
	if r.Method != http.MethodPost {
		writeJSON(w, http.StatusMethodNotAllowed, map[string]string{"error": "method not allowed"})
		return
	}
	started := e.refreshStickersAsync(sr)
	status := "started"
	if !started {
		status = "already-running"
	}
	writeJSON(w, http.StatusAccepted, map[string]any{
		"status": status,
		"counts": e.stickerCounts(sr.name),
	})
}

func (e *Engine) markStickerSent(session, sha string, ts int64) {
	if session == "" || sha == "" {
		return
	}
	if ts <= 0 {
		ts = time.Now().Unix()
	}
	e.applyLibraryRelation(session, stickerIngest{
		Meta: stickerMeta{SHA256: sha, LastSentTS: ts}, Recent: true, Source: "sent",
	})
}
