package main

import (
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"go.mau.fi/whatsmeow"
	"go.mau.fi/whatsmeow/appstate"
	waE2E "go.mau.fi/whatsmeow/proto/waE2E"
	"go.mau.fi/whatsmeow/proto/waHistorySync"
	"go.mau.fi/whatsmeow/proto/waSyncAction"
	"go.mau.fi/whatsmeow/types"
	"go.mau.fi/whatsmeow/types/events"
	"google.golang.org/protobuf/proto"
	_ "modernc.org/sqlite"
)

func fakeStickerBytes(seed string) []byte { return []byte("synthetic-sticker-" + seed) }

func fakeStickerMeta(seed string) stickerMeta {
	data := fakeStickerBytes(seed)
	sum := sha256.Sum256(data)
	return stickerMeta{
		SHA256: hex.EncodeToString(sum[:]), Mime: "image/webp",
		DirectPath: "/synthetic/" + seed, FileSHA256: sum[:],
		FileLength: uint64(len(data)), Width: 512, Height: 512,
	}
}

func newStickerTestEngine(t *testing.T) (*Engine, *SessionRunner) {
	t.Helper()
	dir := t.TempDir()
	db, err := sql.Open("sqlite", "file:"+filepath.ToSlash(filepath.Join(dir, "cache.db"))+"?_pragma=busy_timeout(5000)")
	if err != nil {
		t.Fatal(err)
	}
	db.SetMaxOpenConns(1)
	t.Cleanup(func() { _ = db.Close() })
	if err := initCacheSchema(db); err != nil {
		t.Fatal(err)
	}
	eng := &Engine{
		apiKey: "test", dataDir: dir, mediaDir: filepath.Join(dir, "media"),
		cacheDB: db, sessions: make(map[string]*SessionRunner),
	}
	runner := &SessionRunner{name: "default"}
	eng.sessions["default"] = runner
	eng.stickerDownload = func(ctx context.Context, r *SessionRunner, msg whatsmeow.DownloadableMessage) ([]byte, error) {
		seed := strings.TrimPrefix(msg.GetDirectPath(), "/synthetic/")
		if seed == msg.GetDirectPath() || seed == "" || strings.HasPrefix(seed, "fail") {
			return nil, fmt.Errorf("synthetic download failure")
		}
		return fakeStickerBytes(seed), nil
	}
	return eng, runner
}

func TestStickerHistoryRecentFavoriteIngestNoCap(t *testing.T) {
	eng, runner := newStickerTestEngine(t)
	var batch []stickerIngest
	for i := 0; i < 75; i++ {
		meta := fakeStickerMeta(fmt.Sprintf("recent-%d", i))
		m := &waHistorySync.StickerMetadata{
			FileSHA256: meta.FileSHA256, DirectPath: proto.String(meta.DirectPath),
			Mimetype: proto.String("image/webp"), LastStickerSentTS: proto.Int64(int64(1000 + i)),
		}
		batch = append(batch, stickerIngest{Meta: stickerMetaFromHistory(m), Recent: true, Source: "history-recent"})
	}
	for i := 0; i < 30; i++ {
		meta := fakeStickerMeta(fmt.Sprintf("fav-%d", i))
		m := &waHistorySync.StickerMetadata{
			FileSHA256: meta.FileSHA256, DirectPath: proto.String(meta.DirectPath),
			Mimetype: proto.String("image/webp"),
		}
		batch = append(batch, stickerIngest{Meta: stickerMetaFromHistory(m), Favorite: true, FavoriteSet: true, Source: "history-favorite"})
	}
	result := eng.ingestStickers(context.Background(), runner, batch)
	if result.Total != 105 || result.Ready != 105 || result.Failed != 0 {
		t.Fatalf("expected all 105 ready, got %+v", result)
	}
	counts := eng.stickerCounts("default")
	if counts.Total != 105 || counts.Recent != 75 || counts.Favorite != 30 {
		t.Fatalf("unexpected counts %+v", counts)
	}
	meta := fakeStickerMeta("recent-74")
	if !eng.stickerFileReady(meta.SHA256) {
		t.Fatalf("expected cached file for %s", meta.SHA256)
	}
	if _, err := os.Stat(filepath.Join(eng.mediaDir, "stickers", meta.SHA256+".webp")); err != nil {
		t.Fatal(err)
	}
}

func TestStickerIngestFailureIsPendingAndRetryable(t *testing.T) {
	eng, runner := newStickerTestEngine(t)
	meta := fakeStickerMeta("fail-1")
	result := eng.ingestStickers(context.Background(), runner, []stickerIngest{
		{Meta: meta, Recent: true, Source: "history-recent"},
	})
	if result.Ready != 0 || result.Failed != 1 {
		t.Fatalf("expected one honest failure, got %+v", result)
	}
	if counts := eng.stickerCounts("default"); counts.Total != 1 || counts.Failed != 1 || counts.Recent != 1 {
		t.Fatalf("failed sticker must stay visible, counts %+v", counts)
	}
	eng.stickerDownload = func(ctx context.Context, r *SessionRunner, msg whatsmeow.DownloadableMessage) ([]byte, error) {
		return fakeStickerBytes("fail-1"), nil
	}
	retry := eng.retryPendingStickers(context.Background(), runner)
	if retry.Ready != 1 || retry.Failed != 0 {
		t.Fatalf("expected retry recovery, got %+v", retry)
	}
	if counts := eng.stickerCounts("default"); counts.Failed != 0 || counts.Pending != 0 {
		t.Fatalf("pending must clear, counts %+v", counts)
	}
}

func TestStickerAppStateFavoriteAndRemoveRecent(t *testing.T) {
	eng, runner := newStickerTestEngine(t)
	meta := fakeStickerMeta("appstate-1")
	indexHash := base64.StdEncoding.EncodeToString(meta.FileSHA256)
	eng.applyLibraryRelation("default", stickerIngest{
		Meta: meta, Recent: true, Favorite: true, FavoriteSet: true, Source: "test",
	})
	eng.markStickerSent("default", meta.SHA256, 5000)
	remove := func(guard int64) {
		evt := &events.AppState{
			Index: []string{appstate.IndexRemoveRecentSticker, indexHash},
			SyncActionValue: &waSyncAction.SyncActionValue{
				RemoveRecentStickerAction: &waSyncAction.RemoveRecentStickerAction{
					LastStickerSentTS: proto.Int64(guard),
				},
			},
		}
		if !eng.handleStickerAppState(runner, evt) {
			t.Fatal("removeRecentSticker not handled")
		}
	}
	remove(4000)
	if c := eng.stickerCounts("default"); c.Recent != 1 {
		t.Fatalf("older guard must keep recent, counts %+v", c)
	}
	remove(6000)
	if c := eng.stickerCounts("default"); c.Recent != 0 {
		t.Fatalf("newer guard must drop recent, counts %+v", c)
	}
	unfav := &events.AppState{
		Index: []string{appstate.IndexFavoriteSticker, indexHash},
		SyncActionValue: &waSyncAction.SyncActionValue{
			StickerAction: &waSyncAction.StickerAction{IsFavorite: proto.Bool(false)},
		},
	}
	if !eng.handleStickerAppState(runner, unfav) {
		t.Fatal("favoriteSticker not handled")
	}
	if c := eng.stickerCounts("default"); c.Favorite != 0 || c.Total != 1 {
		t.Fatalf("unfavourite must keep row, counts %+v", c)
	}
	if got := decodeStickerIndexHash(indexHash); got != meta.SHA256 {
		t.Fatalf("index hash decode mismatch %s != %s", got, meta.SHA256)
	}
}

func TestStickerPackFetchIngestsCompletePack(t *testing.T) {
	eng, runner := newStickerTestEngine(t)
	var items []*types.StickerPackItem
	for i := 0; i < 45; i++ {
		meta := fakeStickerMeta(fmt.Sprintf("pack-%d", i))
		items = append(items, &types.StickerPackItem{
			DirectPath: meta.DirectPath, FileHash: meta.FileSHA256,
			MimeType: "image/webp", Width: 512, Height: 512,
		})
	}
	eng.fetchStickerPack = func(ctx context.Context, r *SessionRunner, packID string) (*types.StickerPack, error) {
		if packID != "synthetic-pack" {
			return nil, fmt.Errorf("unknown pack")
		}
		return &types.StickerPack{
			StickerPackID: packID, Name: "Paket Sintetis", Publisher: "Uji", Stickers: items,
		}, nil
	}
	result, err := eng.fetchAndIngestPack(context.Background(), runner, "synthetic-pack")
	if err != nil {
		t.Fatal(err)
	}
	if result.Total != 45 || result.Ready != 45 || result.Failed != 0 {
		t.Fatalf("complete pack must ingest, got %+v", result)
	}
	packs := eng.listStickerPacks("default")
	if len(packs) != 1 || packs[0].Name != "Paket Sintetis" ||
		packs[0].StickerCount != 45 || packs[0].ReadyCount != 45 || packs[0].State != "ready" {
		t.Fatalf("unexpected pack %+v", packs)
	}
	if _, err := eng.fetchAndIngestPack(context.Background(), runner, "tidak-ada"); err == nil {
		t.Fatal("expected error for unknown pack")
	}
	foundFailed := false
	for _, p := range eng.listStickerPacks("default") {
		if p.PackID == "tidak-ada" && p.State == "failed" && p.StickerCount == 0 && p.Error != "" {
			foundFailed = true
		}
	}
	if !foundFailed {
		t.Fatal("unknown pack must be recorded failed with error")
	}
}

func TestStickerListEndpointPaginationAndSessionFilter(t *testing.T) {
	eng, runner := newStickerTestEngine(t)
	var batch []stickerIngest
	for i := 0; i < 130; i++ {
		batch = append(batch, stickerIngest{
			Meta: fakeStickerMeta(fmt.Sprintf("page-%d", i)), Recent: i%2 == 0,
			Favorite: i%5 == 0, FavoriteSet: i%5 == 0, Source: "test",
		})
	}
	if result := eng.ingestStickers(context.Background(), runner, batch); result.Ready != 130 {
		t.Fatalf("setup ingest failed %+v", result)
	}
	other := &SessionRunner{name: "lain"}
	eng.ingestStickers(context.Background(), other, []stickerIngest{
		{Meta: fakeStickerMeta("other-1"), Recent: true, Source: "test"},
	})
	get := func(query string) map[string]any {
		req := httptest.NewRequest(http.MethodGet, "/api/default/stickers?"+query, nil)
		rec := httptest.NewRecorder()
		eng.handleListStickers(rec, req, runner)
		if rec.Code != http.StatusOK {
			t.Fatalf("list %s status %d body %s", query, rec.Code, rec.Body.String())
		}
		var body map[string]any
		if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
			t.Fatal(err)
		}
		return body
	}
	page1 := get("limit=50&offset=0")
	if page1["total"].(float64) != 130 || page1["hasMore"] != true || len(page1["items"].([]any)) != 50 {
		t.Fatalf("unexpected first page total=%v hasMore=%v", page1["total"], page1["hasMore"])
	}
	page3 := get("limit=50&offset=100")
	if len(page3["items"].([]any)) != 30 || page3["hasMore"] != false {
		t.Fatalf("unexpected last page")
	}
	if fav := get("category=favorite&limit=500"); fav["total"].(float64) != 26 {
		t.Fatalf("expected 26 favourites got %v", fav["total"])
	}
	if recent := get("category=recent&limit=500"); recent["total"].(float64) != 65 {
		t.Fatalf("expected 65 recent got %v", recent["total"])
	}
	bad := httptest.NewRequest(http.MethodGet, "/api/default/stickers?category=xyz", nil)
	rec := httptest.NewRecorder()
	eng.handleListStickers(rec, bad, runner)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("unknown category must be 400 got %d", rec.Code)
	}
}

func TestStickerLegacyMigrationAndPackMessageExtract(t *testing.T) {
	dir := t.TempDir()
	db, err := sql.Open("sqlite", "file:"+filepath.ToSlash(filepath.Join(dir, "cache.db")))
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	db.SetMaxOpenConns(1)
	if _, err := db.Exec(`CREATE TABLE stickers (
		sha256 TEXT PRIMARY KEY NOT NULL, session_name TEXT NOT NULL,
		local_path TEXT NOT NULL, mimetype TEXT NOT NULL DEFAULT 'image/webp',
		is_favorite INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL DEFAULT 0)`); err != nil {
		t.Fatal(err)
	}
	meta := fakeStickerMeta("legacy-1")
	if _, err := db.Exec(`INSERT INTO stickers VALUES (?, 'default', ?, 'image/webp', 1, 123)`,
		meta.SHA256, filepath.Join(dir, "x.webp")); err != nil {
		t.Fatal(err)
	}
	if err := initCacheSchema(db); err != nil {
		t.Fatal(err)
	}
	if err := initCacheSchema(db); err != nil {
		t.Fatal(err)
	}
	var recent, favorite int
	if err := db.QueryRow(`SELECT is_recent, is_favorite FROM sticker_library
		WHERE session_name = 'default' AND sha256 = ?`, meta.SHA256).Scan(&recent, &favorite); err != nil {
		t.Fatal(err)
	}
	if recent != 1 || favorite != 0 {
		t.Fatalf("legacy must migrate recent-only got %d/%d", recent, favorite)
	}
	em := extractMessageAndMedia(&waE2E.Message{
		StickerPackMessage: &waE2E.StickerPackMessage{
			StickerPackID: proto.String("pack-123"),
			Name:          proto.String("Paket Uji"),
			Publisher:     proto.String("Penerbit Uji"),
		},
	})
	if em.msgType != "sticker_pack" || em.stickerPackID != "pack-123" || em.body == "" {
		t.Fatalf("pack message not extracted %+v", em)
	}
	stk := fakeStickerMeta("msg-1")
	em = extractMessageAndMedia(&waE2E.Message{
		StickerMessage: &waE2E.StickerMessage{
			DirectPath: proto.String(stk.DirectPath), FileSHA256: stk.FileSHA256,
			Mimetype: proto.String("image/webp"), IsAnimated: proto.Bool(true),
		},
	})
	if em.msgType != "sticker" || em.sticker == nil || em.sticker.SHA256 != stk.SHA256 || !em.sticker.IsAnimated {
		t.Fatalf("sticker metadata not extracted %+v", em)
	}
}
