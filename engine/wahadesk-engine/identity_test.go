package main

import (
	"database/sql"
	"path/filepath"
	"testing"

	_ "modernc.org/sqlite"
)

// Synthetic identities only — never real numbers/names.
const (
	testPN      = "6281234567890@s.whatsapp.net"
	testPNPhone = "+62 812-3456-7890"
	testLID     = "621234567890123@lid" // LID user-part starting with 62
	testLID2    = "987654321098765@lid"
)

func newTestEngine(t *testing.T) (*Engine, *SessionRunner) {
	t.Helper()
	dbPath := filepath.Join(t.TempDir(), "cache.db")
	db, err := sql.Open("sqlite", "file:"+filepath.ToSlash(dbPath))
	if err != nil {
		t.Fatal(err)
	}
	db.SetMaxOpenConns(1)
	if err := initCacheSchema(db); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { db.Close() })
	eng := &Engine{cacheDB: db, sessions: map[string]*SessionRunner{}}
	sr := &SessionRunner{name: "default"}
	eng.sessions["default"] = sr
	return eng, sr
}

func TestFormatPhoneFromJIDOnlyPN(t *testing.T) {
	cases := map[string]string{
		testPN:                           testPNPhone,
		"6281234567890:4@s.whatsapp.net": testPNPhone,
		"6281234567890@c.us":             testPNPhone,
		"14155552671@s.whatsapp.net":     "+14155552671",
		testLID:                          "",
		testLID2:                         "",
		"621234567890123@hosted.lid":     "",
		"120363000000000001@g.us":        "",
		"120363000000000002@newsletter":  "",
		"status@broadcast":               "",
		"":                               "",
		"not-a-jid":                      "",
	}
	for in, want := range cases {
		if got := formatPhoneFromJID(in); got != want {
			t.Errorf("formatPhoneFromJID(%q) = %q, want %q", in, got, want)
		}
	}
}

func TestPlaceholderName(t *testing.T) {
	for _, p := range []string{"", "6281234567890", "+62 812-3456-7890", testPN, testLID, "Pengguna WhatsApp"} {
		if !isPlaceholderName(p, testPN) {
			t.Errorf("isPlaceholderName(%q) = false, want true", p)
		}
	}
	for _, r := range []string{"Joko Contoh", "Toko Berkah 88", "~Rina", "Grup Keluarga"} {
		if isPlaceholderName(r, testPN) {
			t.Errorf("isPlaceholderName(%q) = true, want false", r)
		}
	}
}

func TestResolveChatNamePriorityAndLID(t *testing.T) {
	eng, sr := newTestEngine(t)
	if got := eng.resolveChatName(sr, testLID, ""); got != neutralUserLabel {
		t.Fatalf("unknown LID name = %q, want %q", got, neutralUserLabel)
	}
	if got := eng.resolveChatName(sr, testPN, ""); got != testPNPhone {
		t.Fatalf("unknown PN name = %q, want %q", got, testPNPhone)
	}
	eng.recordLIDMapping(sr, testLID, testPN)
	eng.upsertContactNames(sr.name, testPN, contactNames{
		Full: "Joko Contoh", First: "Joko", Business: "Joko Shop", Push: "joko~",
	})
	if got := eng.resolveChatName(sr, testLID, "621234567890123"); got != "Joko Contoh" {
		t.Fatalf("saved name via LID = %q, want Joko Contoh", got)
	}
	if got := eng.resolveChatName(sr, testPN, "+62 812-3456-7890"); got != "Joko Contoh" {
		t.Fatalf("saved name via PN = %q, want Joko Contoh", got)
	}

	eng2, sr2 := newTestEngine(t)
	eng2.upsertContactNames(sr2.name, testPN, contactNames{Business: "Joko Shop", Push: "joko~"})
	if got := eng2.resolveChatName(sr2, testPN, ""); got != "Joko Shop" {
		t.Fatalf("business>push = %q", got)
	}
	if got := eng2.resolveChatName(sr2, testPN, "Nama Konversasi"); got != "Nama Konversasi" {
		t.Fatalf("real fallback>business = %q", got)
	}
	eng2.upsertContactNames(sr2.name, testPN, contactNames{First: "Joko"})
	if got := eng2.resolveChatName(sr2, testPN, "Nama Konversasi"); got != "Joko" {
		t.Fatalf("first>fallback = %q", got)
	}

	eng3, sr3 := newTestEngine(t)
	eng3.upsertContactNames(sr3.name, testLID2, contactNames{Push: "~Rina"})
	if got := eng3.resolveChatName(sr3, testLID2, ""); got != "~Rina" {
		t.Fatalf("pushname for LID = %q", got)
	}
	eng3.upsertContactNames(sr3.name, testLID, contactNames{Redacted: "+62∙∙∙∙∙∙∙∙90"})
	if got := eng3.resolveChatName(sr3, testLID, ""); got != "+62∙∙∙∙∙∙∙∙90" {
		t.Fatalf("redacted = %q", got)
	}
}

func TestCanonicalIdentityAndMerge(t *testing.T) {
	eng, sr := newTestEngine(t)
	_, err := eng.cacheDB.Exec(`
		INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body)
		VALUES ('default', ?, '621234567890123', 2, 100, 'halo dari lid'),
		       ('default', ?, 'Joko Contoh', 1, 90, 'halo dari pn')`, testLID, testPN)
	if err != nil {
		t.Fatal(err)
	}
	_, err = eng.cacheDB.Exec(`
		INSERT INTO messages (session_name, message_id, chat_id, from_jid, to_jid, body, timestamp)
		VALUES ('default', 'm1', ?, ?, 'status@broadcast', 'a', 100),
		       ('default', 'm2', ?, ?, ?, 'b', 90)`, testLID, testLID, testPN, testPN, testPN)
	if err != nil {
		t.Fatal(err)
	}
	eng.recordLIDMapping(sr, testLID, testPN)
	if got := eng.canonicalChatID(sr, testLID); got != testPN {
		t.Fatalf("canonical LID = %q, want %q", got, testPN)
	}
	var chatCount int
	var name string
	if err := eng.cacheDB.QueryRow(`SELECT COUNT(*) FROM chats WHERE session_name='default'`).Scan(&chatCount); err != nil {
		t.Fatal(err)
	}
	if chatCount != 1 {
		t.Fatalf("chats after merge = %d, want 1", chatCount)
	}
	if err := eng.cacheDB.QueryRow(`SELECT name FROM chats WHERE session_name='default' AND chat_id=?`, testPN).Scan(&name); err != nil {
		t.Fatal(err)
	}
	if name != "Joko Contoh" {
		t.Fatalf("merged name = %q", name)
	}
	var msgChats int
	if err := eng.cacheDB.QueryRow(`SELECT COUNT(*) FROM messages WHERE session_name='default' AND chat_id=?`, testPN).Scan(&msgChats); err != nil {
		t.Fatal(err)
	}
	if msgChats != 2 {
		t.Fatalf("messages under PN = %d, want 2", msgChats)
	}
}

func TestHealDigitNamesAndSenderPhone(t *testing.T) {
	eng, sr := newTestEngine(t)
	eng.recordLIDMapping(sr, testLID, testPN)
	eng.upsertContactNames(sr.name, testPN, contactNames{Full: "Joko Contoh"})
	_, err := eng.cacheDB.Exec(`
		INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body)
		VALUES ('default', ?, '621234567890123', 0, 100, 'x'),
		       ('default', '120363000000000001@g.us', 'Grup Uji', 0, 100, 'y')`, testPN)
	if err != nil {
		t.Fatal(err)
	}
	_, err = eng.cacheDB.Exec(`
		INSERT INTO messages (session_name, message_id, chat_id, from_jid, to_jid, body, sender_name, sender_phone, timestamp)
		VALUES ('default', 'g1', '120363000000000001@g.us', ?, '120363000000000001@g.us', 'halo', '621234567890123', '+62 123-4567-890123', 100)`, testLID)
	if err != nil {
		t.Fatal(err)
	}
	if !eng.healIdentityCache(sr) {
		t.Fatal("heal reported no change")
	}
	var chatName, senderName, senderPhone string
	if err := eng.cacheDB.QueryRow(`SELECT name FROM chats WHERE chat_id=?`, testPN).Scan(&chatName); err != nil {
		t.Fatal(err)
	}
	if chatName != "Joko Contoh" {
		t.Fatalf("healed chat name = %q", chatName)
	}
	if err := eng.cacheDB.QueryRow(`SELECT sender_name, sender_phone FROM messages WHERE message_id='g1'`).Scan(&senderName, &senderPhone); err != nil {
		t.Fatal(err)
	}
	if senderName != "Joko Contoh" || senderPhone != testPNPhone {
		t.Fatalf("healed sender = %q / %q", senderName, senderPhone)
	}
}

func TestResolveQuotedSender(t *testing.T) {
	eng, sr := newTestEngine(t)
	eng.recordLIDMapping(sr, testLID, testPN)
	eng.upsertContactNames(sr.name, testPN, contactNames{Full: "Joko Contoh"})
	cases := map[string]string{
		testLID:            "Joko Contoh",
		testPN:             "Joko Contoh",
		"+621234567890123": "Joko Contoh",
		"+6281234567890":   "Joko Contoh",
		testLID2:           neutralUserLabel,
		"Nama Asli":        "Nama Asli",
		"":                 "",
	}
	for in, want := range cases {
		if got := eng.resolveQuotedSender(sr, in); got != want {
			t.Errorf("resolveQuotedSender(%q) = %q, want %q", in, got, want)
		}
	}
}

func TestSaveMessageCanonicalizesAndGuardsNames(t *testing.T) {
	eng, sr := newTestEngine(t)
	eng.recordLIDMapping(sr, testLID, testPN)
	eng.upsertContactNames(sr.name, testPN, contactNames{Full: "Joko Contoh"})
	eng.saveMessage(sr.name, "m1", testLID, "621234567890123", testLID, testPN,
		false, extractedMedia{msgType: "text", body: "halo"}, 100, -1, -1, -1, 0)
	var chatID, name, senderName, senderPhone string
	if err := eng.cacheDB.QueryRow(`SELECT chat_id, name FROM chats WHERE session_name='default'`).Scan(&chatID, &name); err != nil {
		t.Fatal(err)
	}
	if chatID != testPN || name != "Joko Contoh" {
		t.Fatalf("saved chat = %q / %q", chatID, name)
	}
	if err := eng.cacheDB.QueryRow(`SELECT sender_name, sender_phone FROM messages WHERE message_id='m1'`).Scan(&senderName, &senderPhone); err != nil {
		t.Fatal(err)
	}
	if senderName != "Joko Contoh" || senderPhone != testPNPhone {
		t.Fatalf("saved sender = %q / %q", senderName, senderPhone)
	}
	eng.saveMessage(sr.name, "m2", testPN, "+62 812-3456-7890", testPN, testPN,
		false, extractedMedia{msgType: "text", body: "lagi"}, 110, 0, 0, 0, 0)
	if err := eng.cacheDB.QueryRow(`SELECT name FROM chats WHERE chat_id=?`, testPN).Scan(&name); err != nil {
		t.Fatal(err)
	}
	if name != "Joko Contoh" {
		t.Fatalf("name clobbered by placeholder: %q", name)
	}
}
