package main

import (
	"context"
	"encoding/json"
	"errors"
	"net/http/httptest"
	"strings"
	"testing"

	"go.mau.fi/whatsmeow"
	"go.mau.fi/whatsmeow/types"
	"go.mau.fi/whatsmeow/types/events"
)

// fakeGroupAdmin: mock whatsmeow, tidak ada aksi live ke akun asli.
type fakeGroupAdmin struct {
	createdReq   whatsmeow.ReqCreateGroup
	participants []types.JID
	action       whatsmeow.ParticipantChange
	settings     []string
	blocked      []string
	groupInfo    *types.GroupInfo
	err          error
}

func (f *fakeGroupAdmin) CreateGroup(ctx context.Context, req whatsmeow.ReqCreateGroup) (*types.GroupInfo, error) {
	f.createdReq = req
	if f.err != nil {
		return nil, f.err
	}
	info := &types.GroupInfo{JID: types.NewJID("120363000000000001", types.GroupServer)}
	info.Name = req.Name
	info.IsParent = req.IsParent
	info.LinkedParentJID = req.LinkedParentJID
	for _, p := range req.Participants {
		info.Participants = append(info.Participants, types.GroupParticipant{JID: p})
	}
	return info, nil
}
func (f *fakeGroupAdmin) UpdateGroupParticipants(ctx context.Context, jid types.JID, changes []types.JID, action whatsmeow.ParticipantChange) ([]types.GroupParticipant, error) {
	f.participants, f.action = changes, action
	if f.err != nil {
		return nil, f.err
	}
	out := []types.GroupParticipant{}
	for _, p := range changes {
		out = append(out, types.GroupParticipant{JID: p, IsAdmin: action == whatsmeow.ParticipantChangePromote})
	}
	return out, nil
}
func (f *fakeGroupAdmin) SetGroupName(ctx context.Context, jid types.JID, name string) error {
	f.settings = append(f.settings, "name:"+name)
	return f.err
}
func (f *fakeGroupAdmin) SetGroupDescription(ctx context.Context, jid types.JID, d string) error {
	f.settings = append(f.settings, "desc:"+d)
	return f.err
}
func (f *fakeGroupAdmin) SetGroupPhoto(ctx context.Context, jid types.JID, avatar []byte) (string, error) {
	f.settings = append(f.settings, "photo")
	return "pic1", f.err
}
func (f *fakeGroupAdmin) SetGroupAnnounce(ctx context.Context, jid types.JID, v bool) error {
	f.settings = append(f.settings, "announce")
	return f.err
}
func (f *fakeGroupAdmin) SetGroupLocked(ctx context.Context, jid types.JID, v bool) error {
	f.settings = append(f.settings, "locked")
	return f.err
}
func (f *fakeGroupAdmin) SetGroupJoinApprovalMode(ctx context.Context, jid types.JID, v bool) error {
	f.settings = append(f.settings, "join_approval")
	return f.err
}
func (f *fakeGroupAdmin) SetGroupMemberAddMode(ctx context.Context, jid types.JID, m types.GroupMemberAddMode) error {
	f.settings = append(f.settings, "member_add:"+string(m))
	return f.err
}
func (f *fakeGroupAdmin) GetGroupInfo(ctx context.Context, jid types.JID) (*types.GroupInfo, error) {
	if f.groupInfo != nil && f.groupInfo.JID == jid {
		return f.groupInfo, nil
	}
	return &types.GroupInfo{JID: jid}, nil
}
func (f *fakeGroupAdmin) GetGroupInviteLink(ctx context.Context, jid types.JID, reset bool) (string, error) {
	return "https://chat.whatsapp.com/AbCdEfGhIjKlMnOpQrStUv", f.err
}
func (f *fakeGroupAdmin) GetGroupInfoFromLink(ctx context.Context, code string) (*types.GroupInfo, error) {
	info := &types.GroupInfo{JID: types.NewJID("120363000000000002", types.GroupServer), ParticipantCount: 3}
	info.Name = "Grup Pratinjau"
	info.Topic = "Halo"
	return info, f.err
}
func (f *fakeGroupAdmin) JoinGroupWithLink(ctx context.Context, code string) (types.JID, error) {
	return types.NewJID("120363000000000002", types.GroupServer), f.err
}
func (f *fakeGroupAdmin) CreateNewsletter(ctx context.Context, params whatsmeow.CreateNewsletterParams) (*types.NewsletterMetadata, error) {
	if f.err != nil {
		return nil, f.err
	}
	meta := &types.NewsletterMetadata{ID: types.NewJID("120363000000000003", types.NewsletterServer)}
	meta.ThreadMeta.Name.Text = params.Name
	meta.ThreadMeta.Description.Text = params.Description
	return meta, nil
}
func (f *fakeGroupAdmin) GetBlocklist(ctx context.Context, dhash string) (*types.Blocklist, error) {
	return &types.Blocklist{Items: []types.BlocklistItem{
		{PN: types.NewJID("6281200000001", types.DefaultUserServer), Active: true},
		{PN: types.NewJID("6281200000002", types.DefaultUserServer), Active: false},
	}}, f.err
}
func (f *fakeGroupAdmin) UpdateBlocklist(ctx context.Context, jid types.JID, action events.BlocklistChangeAction, dhash string) (*types.Blocklist, error) {
	f.blocked = append(f.blocked, string(action)+":"+jid.String())
	if f.err != nil {
		return nil, f.err
	}
	return f.GetBlocklist(ctx, dhash)
}

const (
	ownPN  = "6281200000099@s.whatsapp.net"
	ownLID = "123456789012345@lid"
	grpJID = "120363000000000001@g.us"
)

func groupAdminTestEngine(t *testing.T, fake *fakeGroupAdmin, role string) *Engine {
	t.Helper()
	eng := testEngineWithCache(t)
	eng.groupAdminOverride = func(sr *SessionRunner) groupAdminClient { return fake }
	eng.ownJIDsOverride = func(sr *SessionRunner) []string { return []string{ownPN, ownLID} }
	info := &types.GroupInfo{JID: types.NewJID("120363000000000001", types.GroupServer)}
	info.Name = "Grup Uji"
	me := types.GroupParticipant{
		JID:         types.NewJID("123456789012345", types.HiddenUserServer),
		PhoneNumber: types.NewJID("6281200000099", types.DefaultUserServer),
		IsAdmin:     role == "admin" || role == "superadmin",
		IsSuperAdmin: role == "superadmin",
	}
	other := types.GroupParticipant{JID: types.NewJID("6281200000001", types.DefaultUserServer)}
	info.Participants = []types.GroupParticipant{me, other}
	info.ParticipantCount = 2
	fake.groupInfo = info
	return eng
}

func doReq(t *testing.T, eng *Engine, method, path, body string) (int, map[string]any) {
	t.Helper()
	req := httptest.NewRequest(method, path, strings.NewReader(body))
	rec := httptest.NewRecorder()
	eng.handleSessionScopedRoutes(rec, req)
	var out map[string]any
	_ = json.Unmarshal(rec.Body.Bytes(), &out)
	return rec.Code, out
}

func TestCreateGroupCommunityChannelMock(t *testing.T) {
	fake := &fakeGroupAdmin{}
	eng := groupAdminTestEngine(t, fake, "admin")

	code, out := doReq(t, eng, "POST", "/api/default/groups", `{"name":"Grup Baru","participants":["6281200000001@s.whatsapp.net","6281200000001@s.whatsapp.net"],"description":"Halo"}`)
	if code != 201 || out["chat_id"] != grpJID || fake.createdReq.IsParent {
		t.Fatalf("create group: %d %+v req=%+v", code, out, fake.createdReq)
	}
	if len(fake.createdReq.Participants) != 1 {
		t.Fatalf("duplikat peserta harus digabung: %+v", fake.createdReq.Participants)
	}
	code, out = doReq(t, eng, "POST", "/api/default/communities", `{"name":"Komunitas Baru"}`)
	if code != 201 || !fake.createdReq.IsParent || out["is_community"] != true {
		t.Fatalf("create community: %d %+v", code, out)
	}
	code, out = doReq(t, eng, "POST", "/api/default/channels", `{"name":"Saluran Baru","description":"Info"}`)
	if code != 201 || out["chat_id"] != "120363000000000003@newsletter" {
		t.Fatalf("create channel: %d %+v", code, out)
	}
	// Validasi jujur, bukan senyap.
	if code, _ := doReq(t, eng, "POST", "/api/default/groups", `{"name":"Tanpa Anggota","participants":[]}`); code != 400 {
		t.Fatalf("grup tanpa anggota harus 400, dapat %d", code)
	}
	if code, _ := doReq(t, eng, "POST", "/api/default/groups", `{"name":"X","participants":["120363000000000001@g.us"]}`); code != 400 {
		t.Fatalf("peserta grup harus 400, dapat %d", code)
	}
}

func TestJoinGroupInvitePreviewMock(t *testing.T) {
	fake := &fakeGroupAdmin{}
	eng := groupAdminTestEngine(t, fake, "member")
	code, out := doReq(t, eng, "POST", "/api/default/groups/invite-info", `{"code":"https://chat.whatsapp.com/AbCdEfGhIjKlMnOpQrStUv"}`)
	if code != 200 || out["name"] != "Grup Pratinjau" {
		t.Fatalf("invite-info: %d %+v", code, out)
	}
	code, out = doReq(t, eng, "POST", "/api/default/groups/join", `{"code":"AbCdEfGhIjKlMnOpQrStUv"}`)
	if code != 200 || out["chat_id"] != "120363000000000002@g.us" {
		t.Fatalf("join: %d %+v", code, out)
	}
	if code, _ := doReq(t, eng, "POST", "/api/default/groups/join", `{"code":"https://evil.example.com/AbCdEfGhIjKl"}`); code != 400 {
		t.Fatalf("URL asing harus 400, dapat %d", code)
	}
}

func TestGroupAdminGateAndActionsMock(t *testing.T) {
	// Anggota biasa: semua kontrol admin ditolak 403 sebelum API dipanggil.
	fake := &fakeGroupAdmin{}
	eng := groupAdminTestEngine(t, fake, "member")
	if code, out := doReq(t, eng, "POST", "/api/default/groups/"+grpJID+"/participants", `{"action":"remove","participants":["6281200000001@s.whatsapp.net"]}`); code != 403 || out["error"] == nil {
		t.Fatalf("member remove harus 403: %d %+v", code, out)
	}
	if code, _ := doReq(t, eng, "POST", "/api/default/groups/"+grpJID+"/settings", `{"announce_only":true}`); code != 403 {
		t.Fatalf("member settings harus 403, dapat %d", code)
	}
	if len(fake.settings) != 0 || fake.action != "" {
		t.Fatalf("API admin tidak boleh dipanggil untuk member: %+v %q", fake.settings, fake.action)
	}

	// Admin: tambah/promote/demote/hapus + settings + tautan.
	fake2 := &fakeGroupAdmin{}
	eng2 := groupAdminTestEngine(t, fake2, "admin")
	for _, action := range []string{"add", "promote", "demote", "remove"} {
		code, _ := doReq(t, eng2, "POST", "/api/default/groups/"+grpJID+"/participants", `{"action":"`+action+`","participants":["6281200000001@s.whatsapp.net"]}`)
		if code != 200 || string(fake2.action) != action {
			t.Fatalf("participants %s: %d action=%q", action, code, fake2.action)
		}
	}
	code, out := doReq(t, eng2, "POST", "/api/default/groups/"+grpJID+"/settings",
		`{"name":"Nama Baru","description":"Deskripsi","announce_only":true,"locked":true,"join_approval":true,"member_add_admin_only":true}`)
	if code != 200 || out["my_role"] != "admin" || out["announce_only"] != true || out["locked"] != true {
		t.Fatalf("settings: %d %+v", code, out)
	}
	if len(fake2.settings) != 6 {
		t.Fatalf("settings diterapkan: %v", fake2.settings)
	}
	code, out = doReq(t, eng2, "GET", "/api/default/groups/"+grpJID+"/invite-link", "")
	if code != 200 || !strings.Contains(out["invite_link"].(string), "chat.whatsapp.com") {
		t.Fatalf("invite-link: %d %+v", code, out)
	}
}

func TestBlockUnblockListAndReportHonestMock(t *testing.T) {
	fake := &fakeGroupAdmin{}
	eng := groupAdminTestEngine(t, fake, "member")
	req := httptest.NewRequest("GET", "/api/default/contacts/blocked", nil)
	rec := httptest.NewRecorder()
	eng.handleSessionScopedRoutes(rec, req)
	var list []map[string]any
	if rec.Code != 200 || json.Unmarshal(rec.Body.Bytes(), &list) != nil || len(list) != 1 {
		t.Fatalf("blocked list: %d %s", rec.Code, rec.Body.String())
	}
	code, out := doReq(t, eng, "POST", "/api/default/contacts/6281200000001@s.whatsapp.net/block", `{}`)
	if code != 200 || out["blocked"] != true || len(fake.blocked) != 1 {
		t.Fatalf("block: %d %+v %v", code, out, fake.blocked)
	}
	code, out = doReq(t, eng, "POST", "/api/default/contacts/6281200000001@s.whatsapp.net/unblock", `{}`)
	if code != 200 || out["blocked"] != false {
		t.Fatalf("unblock: %d %+v", code, out)
	}
	// Report tidak ada API-nya: 501 jujur, bukan sukses palsu.
	code, out = doReq(t, eng, "POST", "/api/default/contacts/6281200000001@s.whatsapp.net/report", `{}`)
	if code != 501 || !strings.Contains(out["error"].(string), "tidak tersedia") {
		t.Fatalf("report harus 501 jujur: %d %+v", code, out)
	}
	// Grup tidak bisa diblokir sebagai kontak.
	if code, _ := doReq(t, eng, "POST", "/api/default/contacts/"+grpJID+"/block", `{}`); code != 400 {
		t.Fatalf("blokir grup harus 400, dapat %d", code)
	}
}

func TestGroupAdminErrorNotSilentMock(t *testing.T) {
	fake := &fakeGroupAdmin{err: errors.New("server menolak")}
	eng := groupAdminTestEngine(t, fake, "admin")
	code, out := doReq(t, eng, "POST", "/api/default/groups", `{"name":"Gagal","participants":["6281200000001@s.whatsapp.net"]}`)
	if code != 502 || !strings.Contains(out["error"].(string), "server menolak") {
		t.Fatalf("error harus diteruskan: %d %+v", code, out)
	}
}
