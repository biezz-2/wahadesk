package main

import (
	"context"
	"database/sql"
	"errors"
	"path/filepath"
	"testing"
	"time"

	"go.mau.fi/whatsmeow/types"
	_ "modernc.org/sqlite"
)

// JID sintetis; bukan data pribadi.
func mustJID(t *testing.T, s string) types.JID {
	t.Helper()
	j, err := types.ParseJID(s)
	if err != nil {
		t.Fatalf("parse %s: %v", s, err)
	}
	return j
}

func groupFixture(t *testing.T, jid, name, parent string, isParent, isDefaultSub bool) *types.GroupInfo {
	t.Helper()
	g := &types.GroupInfo{JID: mustJID(t, jid)}
	g.Name = name
	g.IsParent = isParent
	g.IsDefaultSubGroup = isDefaultSub
	if parent != "" {
		g.LinkedParentJID = mustJID(t, parent)
	}
	return g
}

const (
	commA  = "120363000000000101@g.us"
	annA   = "120363000000000102@g.us"
	subA1  = "120363000000000103@g.us"
	subA2  = "120363000000000104@g.us" // belum diikuti (joinable)
	commB  = "120363000000000201@g.us"
	annB   = "120363000000000202@g.us" // pengumuman belum diikuti
	subB1  = "120363000000000203@g.us"
	orphan = "120363000000000301@g.us" // parent tidak ada di joined groups
	subO   = "120363000000000302@g.us"
	plain  = "120363000000000401@g.us" // grup biasa tanpa komunitas
)

func TestBuildCommunityTreeMapsParentAnnouncementJoinedAndJoinable(t *testing.T) {
	groups := []*types.GroupInfo{
		groupFixture(t, commA, "Komunitas A", "", true, false),
		groupFixture(t, annA, "Pengumuman A", commA, false, true),
		groupFixture(t, subA1, "Subgrup Satu", commA, false, false),
		groupFixture(t, commB, "Komunitas B", "", true, false),
		groupFixture(t, subB1, "Subgrup B", commB, false, false),
		groupFixture(t, subO, "Subgrup Yatim", orphan, false, false),
		groupFixture(t, plain, "Grup Biasa", "", false, false),
	}
	subs := map[string][]*types.GroupLinkTarget{
		commA: {
			{JID: mustJID(t, annA), GroupName: types.GroupName{Name: "Pengumuman A"}, GroupIsDefaultSub: types.GroupIsDefaultSub{IsDefaultSubGroup: true}},
			{JID: mustJID(t, subA1), GroupName: types.GroupName{Name: "Subgrup Satu"}},
			{JID: mustJID(t, subA2), GroupName: types.GroupName{Name: "Subgrup Belum Diikuti"}},
			{JID: mustJID(t, subA2), GroupName: types.GroupName{Name: "Duplikat"}},
		},
		commB: {
			{JID: mustJID(t, annB), GroupName: types.GroupName{Name: "Pengumuman B"}, GroupIsDefaultSub: types.GroupIsDefaultSub{IsDefaultSubGroup: true}},
		},
	}
	errs := map[string]error{commB: errors.New("timeout")}
	nodes := buildCommunityTree(groups, subs, errs)
	if len(nodes) != 3 {
		t.Fatalf("expected 3 communities (A, B, orphan parent), got %d: %+v", len(nodes), nodes)
	}
	byJID := map[string]communityNode{}
	for _, n := range nodes {
		byJID[n.JID] = n
	}
	a := byJID[commA]
	if a.AnnouncementJID == nil || *a.AnnouncementJID != annA || !a.AnnouncementJoined {
		t.Fatalf("announcement A wrong: %+v", a)
	}
	if a.AnnouncementName == nil || *a.AnnouncementName != "Pengumuman A" {
		t.Fatalf("announcement name must come from GroupInfo, got %+v", a.AnnouncementName)
	}
	if len(a.JoinedDetails) != 1 || a.JoinedDetails[0].Name != "Subgrup Satu" || a.JoinedDetails[0].CommunityName != "Komunitas A" {
		t.Fatalf("joined subgroup detail wrong: %+v", a.JoinedDetails)
	}
	if len(a.JoinedSubgroups) != 1 || a.JoinedSubgroups[0] != subA1 {
		t.Fatalf("legacy joined_subgroups wrong: %v", a.JoinedSubgroups)
	}
	if len(a.Joinable) != 1 || a.Joinable[0].ChatID != subA2 || a.Joinable[0].Name != "Subgrup Belum Diikuti" || a.Joinable[0].Joined {
		t.Fatalf("joinable subgroup (incl. dedupe) wrong: %+v", a.Joinable)
	}
	if a.Error != nil {
		t.Fatalf("community A must not carry B's error: %v", *a.Error)
	}
	b := byJID[commB]
	if b.AnnouncementJID == nil || *b.AnnouncementJID != annB || b.AnnouncementJoined {
		t.Fatalf("unjoined announcement must still show, marked not joined: %+v", b)
	}
	if b.Error == nil {
		t.Fatal("per-community error must be reported, not silent")
	}
	o := byJID[orphan]
	if o.Name != "" {
		t.Fatalf("orphan parent name must be empty, never raw JID, got %q", o.Name)
	}
	if len(o.JoinedDetails) != 1 || o.JoinedDetails[0].Name != "Subgrup Yatim" {
		t.Fatalf("orphan subgroup wrong: %+v", o.JoinedDetails)
	}
}

type fakeCommunitySource struct {
	groups   []*types.GroupInfo
	subs     map[string][]*types.GroupLinkTarget
	subErr   map[string]error
	subDelay map[string]time.Duration
	parent   map[string]*types.GroupInfo
}

func (f *fakeCommunitySource) GetJoinedGroups(ctx context.Context) ([]*types.GroupInfo, error) {
	return f.groups, nil
}
func (f *fakeCommunitySource) GetSubGroups(ctx context.Context, community types.JID) ([]*types.GroupLinkTarget, error) {
	jid := community.ToNonAD().String()
	if d := f.subDelay[jid]; d > 0 {
		select {
		case <-time.After(d):
		case <-ctx.Done():
			return nil, ctx.Err()
		}
	}
	if err := f.subErr[jid]; err != nil {
		return nil, err
	}
	return f.subs[jid], nil
}
func (f *fakeCommunitySource) GetGroupInfo(ctx context.Context, jid types.JID) (*types.GroupInfo, error) {
	if g, ok := f.parent[jid.ToNonAD().String()]; ok {
		return g, nil
	}
	return nil, errors.New("not found")
}

func TestFetchCommunityTreePerCommunityTimeoutAndParentName(t *testing.T) {
	src := &fakeCommunitySource{
		groups: []*types.GroupInfo{
			groupFixture(t, commA, "Komunitas A", "", true, false),
			groupFixture(t, subA1, "Subgrup Satu", commA, false, false),
			groupFixture(t, commB, "Komunitas B", "", true, false),
			groupFixture(t, subO, "Subgrup Yatim", orphan, false, false),
		},
		subs: map[string][]*types.GroupLinkTarget{
			commA:  {{JID: mustJID(t, subA2), GroupName: types.GroupName{Name: "Joinable A"}}},
			orphan: {},
		},
		// B lambat melewati timeout per komunitas; A dan orphan tetap utuh.
		subDelay: map[string]time.Duration{commB: 5 * time.Second},
		parent: map[string]*types.GroupInfo{
			orphan: groupFixture(t, orphan, "Komunitas Yatim", "", true, false),
		},
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	nodes, err := fetchCommunityTree(ctx, src, 100*time.Millisecond)
	if err != nil {
		t.Fatal(err)
	}
	byJID := map[string]communityNode{}
	for _, n := range nodes {
		byJID[n.JID] = n
	}
	if len(byJID[commA].Joinable) != 1 || byJID[commA].Error != nil {
		t.Fatalf("fast community must be complete despite slow sibling: %+v", byJID[commA])
	}
	if byJID[commB].Error == nil {
		t.Fatal("timed-out community must carry an honest error")
	}
	if byJID[orphan].Name != "Komunitas Yatim" {
		t.Fatalf("orphan parent name must be fetched from GroupInfo, got %q", byJID[orphan].Name)
	}
}

func TestPersistAndLoadCommunityTreeRoundTrip(t *testing.T) {
	db, err := sql.Open("sqlite", filepath.Join(t.TempDir(), "cache.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	if _, err := db.Exec(`CREATE TABLE chats (
		session_name TEXT NOT NULL, chat_id TEXT NOT NULL, name TEXT NOT NULL,
		unread_count INTEGER NOT NULL DEFAULT 0, last_message_ts INTEGER NOT NULL DEFAULT 0,
		last_message_body TEXT NOT NULL DEFAULT '', is_archived INTEGER NOT NULL DEFAULT 0,
		is_pinned INTEGER NOT NULL DEFAULT 0, is_channel INTEGER NOT NULL DEFAULT 0,
		PRIMARY KEY (session_name, chat_id))`); err != nil {
		t.Fatal(err)
	}
	if err := ensureCommunitySchema(db); err != nil {
		t.Fatal(err)
	}
	// Baris chat lama dengan relasi basi harus dibersihkan.
	if _, err := db.Exec(`INSERT INTO chats (session_name, chat_id, name, community_jid) VALUES ('default', ?, 'Grup Biasa', ?)`, plain, commA); err != nil {
		t.Fatal(err)
	}
	nodes := buildCommunityTree(
		[]*types.GroupInfo{
			groupFixture(t, commA, "Komunitas A", "", true, false),
			groupFixture(t, annA, "Pengumuman A", commA, false, true),
			groupFixture(t, subA1, "Subgrup Tanpa Percakapan", commA, false, false),
		},
		map[string][]*types.GroupLinkTarget{
			commA: {{JID: mustJID(t, subA2), GroupName: types.GroupName{Name: "Joinable A"}}},
		},
		nil,
	)
	if err := persistCommunityTree(db, "default", nodes); err != nil {
		t.Fatal(err)
	}
	loaded, err := loadCommunityTree(db, "default")
	if err != nil {
		t.Fatal(err)
	}
	if len(loaded) != 1 || loaded[0].Name != "Komunitas A" ||
		loaded[0].AnnouncementJID == nil || *loaded[0].AnnouncementJID != annA || !loaded[0].AnnouncementJoined ||
		len(loaded[0].JoinedDetails) != 1 || loaded[0].JoinedDetails[0].Name != "Subgrup Tanpa Percakapan" ||
		len(loaded[0].Joinable) != 1 || loaded[0].Joinable[0].Name != "Joinable A" {
		t.Fatalf("round trip wrong: %+v", loaded)
	}
	// Relasi mengalir ke chats untuk subgrup tanpa percakapan + pengumuman;
	// joinable TIDAK menjadi chat; parent ditandai; relasi basi bersih.
	check := func(chatID string) (commJID, commName string, isAnn, isParent int, found bool) {
		err := db.QueryRow(`SELECT community_jid, community_name, is_announcement, is_community_parent FROM chats WHERE session_name='default' AND chat_id=?`, chatID).
			Scan(&commJID, &commName, &isAnn, &isParent)
		return commJID, commName, isAnn, isParent, err == nil
	}
	if cj, cn, _, _, ok := check(subA1); !ok || cj != commA || cn != "Komunitas A" {
		t.Fatalf("subgroup chat relation wrong: %q %q %v", cj, cn, ok)
	}
	if _, _, isAnn, _, ok := check(annA); !ok || isAnn != 1 {
		t.Fatalf("announcement chat wrong: ann=%d ok=%v", isAnn, ok)
	}
	if _, _, _, isParent, ok := check(commA); !ok || isParent != 1 {
		t.Fatalf("parent chat wrong: parent=%d ok=%v", isParent, ok)
	}
	if _, _, _, _, ok := check(subA2); ok {
		t.Fatal("joinable subgroup must not become a chat row")
	}
	if cj, _, _, _, ok := check(plain); !ok || cj != "" {
		t.Fatalf("stale relation must be cleared, got %q", cj)
	}
	// Fallback: error live mempertahankan joinable tersimpan + error jujur.
	broken := buildCommunityTree(
		[]*types.GroupInfo{groupFixture(t, commA, "Komunitas A", "", true, false)},
		nil,
		map[string]error{commA: errors.New("timeout")},
	)
	merged := mergePersistedFallback(broken, loaded)
	if len(merged[0].Joinable) != 1 || merged[0].Error == nil {
		t.Fatalf("persisted fallback wrong: %+v", merged[0])
	}
}
