package main

// Pohon komunitas persisten (issue 7).
//
// Relasi yang benar-benar ada di protokol whatsmeow:
//   - Komunitas = grup parent (GroupInfo.IsParent).
//   - Subgrup terhubung lewat GroupInfo.LinkedParentJID; grup pengumuman
//     adalah subgrup default (IsDefaultSubGroup).
//   - Subgrup yang belum diikuti hanya terlihat lewat GetSubGroups(parent),
//     yang mengembalikan GroupLinkTarget (JID + nama + flag pengumuman).
//   - Channel (@newsletter) TIDAK punya relasi parent/linked ke grup atau
//     komunitas di whatsmeow: NewsletterMetadata hanya berisi ID, state,
//     thread metadata (nama/deskripsi/dll) dan viewer metadata. Jadi channel
//     dimodelkan terpisah sebagai chat is_channel; tidak ada relasi
//     channel<->komunitas yang bisa ditampilkan tanpa mengarang data.

import (
	"context"
	"database/sql"
	"fmt"
	"log"
	"sort"
	"strings"
	"sync"
	"time"

	"go.mau.fi/whatsmeow/types"
	"go.mau.fi/whatsmeow/types/events"
)

// communitySubgroup adalah satu subgrup (diikuti, pengumuman, atau bisa
// diikuti) beserta namanya dari GroupInfo/GroupLinkTarget, sehingga UI tidak
// pernah bergantung pada jendela chat untuk menampilkan nama.
type communitySubgroup struct {
	ChatID           string `json:"chat_id"`
	Name             string `json:"name"`
	Description      string `json:"description"`
	CommunityJID     string `json:"community_jid"`
	CommunityName    string `json:"community_name"`
	ParticipantCount int    `json:"participant_count"`
	Members          []any  `json:"members"`
	IsAnnouncement   bool   `json:"is_announcement"`
	CanAddGroup      bool   `json:"can_add_group"`
	Joined           bool   `json:"joined"`
}

// communityNode adalah satu komunitas beserta seluruh pohonnya. Field
// joined_subgroups (daftar JID) dipertahankan untuk kompatibilitas klien
// lama; joined_subgroup_details membawa nama/metadata yang sama.
type communityNode struct {
	JID                string              `json:"jid"`
	Name               string              `json:"name"`
	Description        string              `json:"description"`
	AnnouncementJID    *string             `json:"announcement_jid"`
	AnnouncementName   *string             `json:"announcement_name"`
	AnnouncementJoined bool                `json:"announcement_joined"`
	JoinedSubgroups    []string            `json:"joined_subgroups"`
	JoinedDetails      []communitySubgroup `json:"joined_subgroup_details"`
	Joinable           []communitySubgroup `json:"joinable_subgroups"`
	// Error diisi bila sebagian data komunitas ini gagal dimuat (mis.
	// GetSubGroups timeout). Data yang berhasil tetap dikembalikan;
	// kegagalan tidak lagi senyap.
	Error *string `json:"error,omitempty"`
}

func strPtr(s string) *string { return &s }

// buildCommunityTree memetakan hasil GetJoinedGroups + GetSubGroups per
// komunitas menjadi pohon komunitas. Murni (tanpa I/O) agar bisa diuji
// dengan fixture sintetis.
//
//   - groups: semua grup yang diikuti (parent, subgrup, grup biasa).
//   - subsByParent: hasil GetSubGroups per JID komunitas (boleh nil).
//   - errByParent: error GetSubGroups per JID komunitas (boleh nil); error
//     ditempelkan ke node komunitasnya, bukan membuang seluruh daftar.
func buildCommunityTree(groups []*types.GroupInfo, subsByParent map[string][]*types.GroupLinkTarget, errByParent map[string]error) []communityNode {
	nodes := make(map[string]*communityNode)
	joinedSet := make(map[string]struct{})
	ensureNode := func(jid string) *communityNode {
		n, ok := nodes[jid]
		if !ok {
			// Nama sengaja kosong (bukan JID mentah) bila parent tidak ada
			// di daftar grup yang diikuti; pemanggil mencoba mengambil
			// nama parent secara live dan UI menampilkan label generik
			// bila tetap kosong.
			n = &communityNode{JID: jid}
			nodes[jid] = n
		}
		return n
	}

	for _, g := range groups {
		if g == nil {
			continue
		}
		gid := g.JID.ToNonAD().String()
		if gid == "" {
			continue
		}
		joinedSet[gid] = struct{}{}
		if g.IsParent {
			n := ensureNode(gid)
			n.Name = strings.TrimSpace(g.Name)
			n.Description = g.Topic
		}
	}

	// Subgrup yang diikuti (termasuk pengumuman) dari LinkedParentJID.
	joinedDetails := make(map[string]map[string]communitySubgroup)
	for _, g := range groups {
		if g == nil || g.LinkedParentJID.IsEmpty() {
			continue
		}
		pjid := g.LinkedParentJID.ToNonAD().String()
		gid := g.JID.ToNonAD().String()
		if pjid == "" || gid == "" || gid == pjid {
			continue
		}
		n := ensureNode(pjid)
		name := strings.TrimSpace(g.Name)
		if g.IsDefaultSubGroup {
			n.AnnouncementJID = strPtr(gid)
			n.AnnouncementJoined = true
			if name != "" {
				n.AnnouncementName = strPtr(name)
			}
			continue
		}
		if joinedDetails[pjid] == nil {
			joinedDetails[pjid] = make(map[string]communitySubgroup)
		}
		joinedDetails[pjid][gid] = communitySubgroup{
			ChatID:           gid,
			Name:             name,
			Description:      g.Topic,
			CommunityJID:     pjid,
			ParticipantCount: g.ParticipantCount,
			Members:          []any{},
			Joined:           true,
		}
	}

	// Subgrup dari GetSubGroups: yang belum diikuti menjadi joinable;
	// pengumuman yang belum diikuti tetap ditampilkan sebagai pengumuman
	// (sebelumnya dibuang sehingga detail komunitas kehilangan barisnya).
	for pjid, subs := range subsByParent {
		n := ensureNode(pjid)
		seenJoinable := make(map[string]struct{})
		for _, sg := range subs {
			if sg == nil {
				continue
			}
			sgid := sg.JID.ToNonAD().String()
			if sgid == "" || sgid == pjid {
				continue
			}
			name := strings.TrimSpace(sg.Name)
			if sg.IsDefaultSubGroup {
				if n.AnnouncementJID == nil {
					n.AnnouncementJID = strPtr(sgid)
					_, n.AnnouncementJoined = joinedSet[sgid]
				}
				if n.AnnouncementName == nil && name != "" {
					n.AnnouncementName = strPtr(name)
				}
				continue
			}
			if _, joined := joinedSet[sgid]; joined {
				// Sudah ada di joinedDetails; lengkapi nama bila kosong.
				if d, ok := joinedDetails[pjid][sgid]; ok && d.Name == "" && name != "" {
					d.Name = name
					joinedDetails[pjid][sgid] = d
				}
				continue
			}
			if _, dup := seenJoinable[sgid]; dup {
				continue
			}
			seenJoinable[sgid] = struct{}{}
			n.Joinable = append(n.Joinable, communitySubgroup{
				ChatID:       sgid,
				Name:         name,
				CommunityJID: pjid,
				Members:      []any{},
				Joined:       false,
			})
		}
	}

	out := make([]communityNode, 0, len(nodes))
	for _, n := range nodes {
		for _, d := range joinedDetails[n.JID] {
			d.CommunityName = n.Name
			n.JoinedDetails = append(n.JoinedDetails, d)
		}
		sortSubgroups(n.JoinedDetails)
		n.JoinedSubgroups = make([]string, 0, len(n.JoinedDetails))
		for _, d := range n.JoinedDetails {
			n.JoinedSubgroups = append(n.JoinedSubgroups, d.ChatID)
		}
		for i := range n.Joinable {
			n.Joinable[i].CommunityName = n.Name
		}
		sortSubgroups(n.Joinable)
		if n.JoinedDetails == nil {
			n.JoinedDetails = []communitySubgroup{}
		}
		if n.Joinable == nil {
			n.Joinable = []communitySubgroup{}
		}
		if err, ok := errByParent[n.JID]; ok && err != nil {
			n.Error = strPtr(fmt.Sprintf("Sebagian grup komunitas ini gagal dimuat: %v", err))
		}
		out = append(out, *n)
	}
	sort.Slice(out, func(i, j int) bool {
		ni, nj := strings.ToLower(out[i].Name), strings.ToLower(out[j].Name)
		if (ni == "") != (nj == "") {
			return nj == "" // yang bernama dulu
		}
		if ni != nj {
			return ni < nj
		}
		return out[i].JID < out[j].JID
	})
	return out
}

func sortSubgroups(s []communitySubgroup) {
	sort.Slice(s, func(i, j int) bool {
		ni, nj := strings.ToLower(s[i].Name), strings.ToLower(s[j].Name)
		if (ni == "") != (nj == "") {
			return nj == ""
		}
		if ni != nj {
			return ni < nj
		}
		return s[i].ChatID < s[j].ChatID
	})
}

// communitySource adalah subset klien whatsmeow yang dibutuhkan pohon
// komunitas; interface agar pemetaan bisa diuji tanpa koneksi live.
type communitySource interface {
	GetJoinedGroups(ctx context.Context) ([]*types.GroupInfo, error)
	GetSubGroups(ctx context.Context, community types.JID) ([]*types.GroupLinkTarget, error)
	GetGroupInfo(ctx context.Context, jid types.JID) (*types.GroupInfo, error)
}

// fetchCommunityTree mengambil grup yang diikuti lalu GetSubGroups per
// komunitas secara paralel terbatas. Setiap komunitas punya timeout sendiri
// (perCommunityTimeout) di dalam deadline keseluruhan ctx, sehingga satu
// komunitas yang lambat tidak memotong komunitas lain secara senyap:
// kegagalannya tercatat di node.Error komunitas itu.
func fetchCommunityTree(ctx context.Context, src communitySource, perCommunityTimeout time.Duration) ([]communityNode, error) {
	groups, err := src.GetJoinedGroups(ctx)
	if err != nil {
		return nil, err
	}

	// Kumpulkan JID komunitas: parent yang diikuti + parent terhubung dari
	// subgrup (parent-nya mungkin tidak ikut terdaftar sebagai grup).
	parentSet := make(map[string]struct{})
	parentNamed := make(map[string]bool)
	for _, g := range groups {
		if g == nil {
			continue
		}
		if g.IsParent {
			jid := g.JID.ToNonAD().String()
			parentSet[jid] = struct{}{}
			parentNamed[jid] = strings.TrimSpace(g.Name) != ""
		}
		if !g.LinkedParentJID.IsEmpty() {
			parentSet[g.LinkedParentJID.ToNonAD().String()] = struct{}{}
		}
	}
	parents := make([]string, 0, len(parentSet))
	for p := range parentSet {
		if p != "" {
			parents = append(parents, p)
		}
	}
	sort.Strings(parents)

	subsByParent := make(map[string][]*types.GroupLinkTarget, len(parents))
	errByParent := make(map[string]error)
	parentNames := make(map[string]string)
	var mu sync.Mutex
	sem := make(chan struct{}, 8)
	var wg sync.WaitGroup
	for _, pjid := range parents {
		wg.Add(1)
		go func(pjid string) {
			defer wg.Done()
			select {
			case sem <- struct{}{}:
				defer func() { <-sem }()
			case <-ctx.Done():
				mu.Lock()
				errByParent[pjid] = ctx.Err()
				mu.Unlock()
				return
			}
			pctx, cancel := context.WithTimeout(ctx, perCommunityTimeout)
			defer cancel()
			parsed, perr := types.ParseJID(pjid)
			if perr != nil {
				mu.Lock()
				errByParent[pjid] = perr
				mu.Unlock()
				return
			}
			subs, serr := src.GetSubGroups(pctx, parsed)
			mu.Lock()
			if serr != nil {
				errByParent[pjid] = serr
			} else {
				subsByParent[pjid] = subs
			}
			mu.Unlock()
			// Parent tanpa nama (tidak ada di GetJoinedGroups): ambil
			// namanya dari GroupInfo agar UI tidak menampilkan JID.
			if !parentNamed[pjid] {
				if info, ierr := src.GetGroupInfo(pctx, parsed); ierr == nil && info != nil && strings.TrimSpace(info.Name) != "" {
					mu.Lock()
					parentNames[pjid] = strings.TrimSpace(info.Name)
					mu.Unlock()
				}
			}
		}(pjid)
	}
	wg.Wait()

	nodes := buildCommunityTree(groups, subsByParent, errByParent)
	for i := range nodes {
		if nodes[i].Name == "" {
			if name, ok := parentNames[nodes[i].JID]; ok {
				nodes[i].Name = name
				for j := range nodes[i].JoinedDetails {
					nodes[i].JoinedDetails[j].CommunityName = name
				}
				for j := range nodes[i].Joinable {
					nodes[i].Joinable[j].CommunityName = name
				}
			}
		}
	}
	return nodes, nil
}

// mergePersistedFallback mengisi bagian pohon yang gagal dimuat live
// (joinable/pengumuman) dari pohon tersimpan, sambil mempertahankan error
// per komunitas agar UI jujur bahwa data itu mungkin basi.
func mergePersistedFallback(nodes, persisted []communityNode) []communityNode {
	byJID := make(map[string]communityNode, len(persisted))
	for _, p := range persisted {
		byJID[p.JID] = p
	}
	for i := range nodes {
		p, ok := byJID[nodes[i].JID]
		if !ok {
			continue
		}
		if nodes[i].Name == "" {
			nodes[i].Name = p.Name
		}
		if nodes[i].Error == nil {
			continue
		}
		if len(nodes[i].Joinable) == 0 && len(p.Joinable) > 0 {
			nodes[i].Joinable = p.Joinable
		}
		if nodes[i].AnnouncementJID == nil && p.AnnouncementJID != nil {
			nodes[i].AnnouncementJID = p.AnnouncementJID
			nodes[i].AnnouncementName = p.AnnouncementName
		}
	}
	return nodes
}

// ensureCommunitySchema membuat tabel pohon komunitas dan kolom relasi di
// chats. Idempotent; aman untuk cache lama.
func ensureCommunitySchema(db *sql.DB) error {
	for _, alter := range []string{
		`ALTER TABLE chats ADD COLUMN community_jid TEXT NOT NULL DEFAULT ''`,
		`ALTER TABLE chats ADD COLUMN community_name TEXT NOT NULL DEFAULT ''`,
		`ALTER TABLE chats ADD COLUMN is_announcement INTEGER NOT NULL DEFAULT 0`,
		`ALTER TABLE chats ADD COLUMN is_community_parent INTEGER NOT NULL DEFAULT 0`,
	} {
		_, _ = db.Exec(alter)
	}
	_, err := db.Exec(`
		CREATE TABLE IF NOT EXISTS communities (
			session_name TEXT NOT NULL,
			community_jid TEXT NOT NULL,
			name TEXT NOT NULL DEFAULT '',
			description TEXT NOT NULL DEFAULT '',
			announcement_jid TEXT NOT NULL DEFAULT '',
			announcement_name TEXT NOT NULL DEFAULT '',
			last_error TEXT NOT NULL DEFAULT '',
			updated_at INTEGER NOT NULL DEFAULT 0,
			PRIMARY KEY (session_name, community_jid)
		);
		CREATE TABLE IF NOT EXISTS community_subgroups (
			session_name TEXT NOT NULL,
			community_jid TEXT NOT NULL,
			subgroup_jid TEXT NOT NULL,
			name TEXT NOT NULL DEFAULT '',
			description TEXT NOT NULL DEFAULT '',
			participant_count INTEGER NOT NULL DEFAULT 0,
			is_announcement INTEGER NOT NULL DEFAULT 0,
			joined INTEGER NOT NULL DEFAULT 0,
			updated_at INTEGER NOT NULL DEFAULT 0,
			PRIMARY KEY (session_name, community_jid, subgroup_jid)
		);
		CREATE INDEX IF NOT EXISTS idx_community_subgroups_session
			ON community_subgroups(session_name, community_jid);
	`)
	return err
}

// persistCommunityTree menyimpan pohon secara transaksional dan mengaliri
// relasi ke baris chats: subgrup yang diikuti + pengumuman mendapat
// community_jid/community_name (termasuk yang belum punya percakapan),
// parent ditandai is_community_parent agar tidak tampil sebagai grup biasa,
// dan relasi basi dibersihkan. Subgrup joinable hanya hidup di tabel pohon,
// bukan sebagai chat (pengguna belum menjadi anggotanya).
func persistCommunityTree(db *sql.DB, session string, nodes []communityNode) error {
	tx, err := db.Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()
	now := time.Now().Unix()
	if _, err := tx.Exec(`DELETE FROM community_subgroups WHERE session_name = ?`, session); err != nil {
		return err
	}
	if _, err := tx.Exec(`DELETE FROM communities WHERE session_name = ?`, session); err != nil {
		return err
	}
	if _, err := tx.Exec(`UPDATE chats SET community_jid = '', community_name = '', is_announcement = 0, is_community_parent = 0 WHERE session_name = ?`, session); err != nil {
		return err
	}
	upsertChat := func(chatID, name, communityJID, communityName string, isAnnouncement, isParent int) error {
		if chatID == "" {
			return nil
		}
		if name == "" {
			name = chatID
		}
		_, err := tx.Exec(`
			INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body, community_jid, community_name, is_announcement, is_community_parent)
			VALUES (?, ?, ?, 0, 0, '', ?, ?, ?, ?)
			ON CONFLICT(session_name, chat_id) DO UPDATE SET
				name = CASE WHEN excluded.name != '' AND excluded.name != excluded.chat_id THEN excluded.name ELSE chats.name END,
				community_jid = excluded.community_jid,
				community_name = excluded.community_name,
				is_announcement = excluded.is_announcement,
				is_community_parent = excluded.is_community_parent
		`, session, chatID, name, communityJID, communityName, isAnnouncement, isParent)
		return err
	}
	for _, n := range nodes {
		annJID, annName, lastErr := "", "", ""
		if n.AnnouncementJID != nil {
			annJID = *n.AnnouncementJID
		}
		if n.AnnouncementName != nil {
			annName = *n.AnnouncementName
		}
		if n.Error != nil {
			lastErr = *n.Error
		}
		if _, err := tx.Exec(`
			INSERT INTO communities (session_name, community_jid, name, description, announcement_jid, announcement_name, last_error, updated_at)
			VALUES (?, ?, ?, ?, ?, ?, ?, ?)
		`, session, n.JID, n.Name, n.Description, annJID, annName, lastErr, now); err != nil {
			return err
		}
		if err := upsertChat(n.JID, n.Name, n.JID, n.Name, 0, 1); err != nil {
			return err
		}
		insertSub := func(s communitySubgroup, joined int) error {
			isAnn := 0
			if s.IsAnnouncement {
				isAnn = 1
			}
			_, err := tx.Exec(`
				INSERT INTO community_subgroups (session_name, community_jid, subgroup_jid, name, description, participant_count, is_announcement, joined, updated_at)
				VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
				ON CONFLICT(session_name, community_jid, subgroup_jid) DO UPDATE SET
					name = excluded.name, description = excluded.description,
					participant_count = excluded.participant_count,
					is_announcement = excluded.is_announcement, joined = excluded.joined,
					updated_at = excluded.updated_at
			`, session, n.JID, s.ChatID, s.Name, s.Description, s.ParticipantCount, isAnn, joined, now)
			return err
		}
		if annJID != "" {
			annJoined := 0
			if n.AnnouncementJoined {
				annJoined = 1
			}
			ann := communitySubgroup{ChatID: annJID, Name: annName, CommunityJID: n.JID, CommunityName: n.Name, IsAnnouncement: true, Joined: n.AnnouncementJoined}
			if err := insertSub(ann, annJoined); err != nil {
				return err
			}
			if n.AnnouncementJoined {
				if err := upsertChat(annJID, annName, n.JID, n.Name, 1, 0); err != nil {
					return err
				}
			}
		}
		for _, d := range n.JoinedDetails {
			if err := insertSub(d, 1); err != nil {
				return err
			}
			if err := upsertChat(d.ChatID, d.Name, n.JID, n.Name, 0, 0); err != nil {
				return err
			}
		}
		for _, j := range n.Joinable {
			if err := insertSub(j, 0); err != nil {
				return err
			}
		}
	}
	return tx.Commit()
}

// loadCommunityTree membaca pohon tersimpan (untuk fallback saat live gagal
// dan agar halaman komunitas tidak kosong hanya karena satu fetch gagal).
func loadCommunityTree(db *sql.DB, session string) ([]communityNode, error) {
	rows, err := db.Query(`
		SELECT community_jid, name, description, announcement_jid, announcement_name, last_error
		FROM communities WHERE session_name = ? ORDER BY name ASC, community_jid ASC
	`, session)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var nodes []communityNode
	index := make(map[string]int)
	for rows.Next() {
		var n communityNode
		var annJID, annName, lastErr string
		if err := rows.Scan(&n.JID, &n.Name, &n.Description, &annJID, &annName, &lastErr); err != nil {
			return nil, err
		}
		if annJID != "" {
			n.AnnouncementJID = strPtr(annJID)
		}
		if annName != "" {
			n.AnnouncementName = strPtr(annName)
		}
		if lastErr != "" {
			n.Error = strPtr(lastErr)
		}
		n.JoinedSubgroups = []string{}
		n.JoinedDetails = []communitySubgroup{}
		n.Joinable = []communitySubgroup{}
		index[n.JID] = len(nodes)
		nodes = append(nodes, n)
	}
	if err := rows.Err(); err != nil {
		return nil, err
	}
	subRows, err := db.Query(`
		SELECT community_jid, subgroup_jid, name, description, participant_count, is_announcement, joined
		FROM community_subgroups WHERE session_name = ?
		ORDER BY name ASC, subgroup_jid ASC
	`, session)
	if err != nil {
		return nil, err
	}
	defer subRows.Close()
	for subRows.Next() {
		var s communitySubgroup
		var isAnn, joined int
		if err := subRows.Scan(&s.CommunityJID, &s.ChatID, &s.Name, &s.Description, &s.ParticipantCount, &isAnn, &joined); err != nil {
			return nil, err
		}
		i, ok := index[s.CommunityJID]
		if !ok {
			continue
		}
		s.CommunityName = nodes[i].Name
		s.IsAnnouncement = isAnn != 0
		s.Joined = joined != 0
		s.Members = []any{}
		if s.IsAnnouncement {
			nodes[i].AnnouncementJoined = s.Joined
			continue // sudah terwakili announcement_jid/name
		}
		if s.Joined {
			nodes[i].JoinedDetails = append(nodes[i].JoinedDetails, s)
			nodes[i].JoinedSubgroups = append(nodes[i].JoinedSubgroups, s.ChatID)
		} else {
			nodes[i].Joinable = append(nodes[i].Joinable, s)
		}
	}
	if err := subRows.Err(); err != nil {
		return nil, err
	}
	if nodes == nil {
		nodes = []communityNode{}
	}
	return nodes, nil
}

// communitiesForSession mengambil pohon live, menggabungkan fallback
// tersimpan untuk komunitas yang sebagian gagal, lalu mempersistensikannya.
// Bila fetch live gagal total tetapi ada pohon tersimpan, pohon tersimpan
// dikembalikan dengan error jujur di setiap node.
func (e *Engine) communitiesForSession(ctx context.Context, sr *SessionRunner) ([]communityNode, error) {
	persisted, _ := loadCommunityTree(e.cacheDB, sr.name)
	nodes, err := fetchCommunityTree(ctx, sr.client, 6*time.Second)
	if err != nil {
		if len(persisted) > 0 {
			msg := fmt.Sprintf("Menampilkan data tersimpan; gagal memperbarui dari WhatsApp: %v", err)
			for i := range persisted {
				persisted[i].Error = strPtr(msg)
			}
			return persisted, nil
		}
		return nil, err
	}
	nodes = mergePersistedFallback(nodes, persisted)
	if perr := persistCommunityTree(e.cacheDB, sr.name, nodes); perr != nil {
		log.Printf("[%s] persist community tree: %v", sr.name, perr)
	}
	return nodes, nil
}

// syncGroupsAndChannels menyinkronkan pohon komunitas dan channel yang
// diikuti setelah Connected / perubahan keanggotaan. Kedua sumber punya
// context dan timeout sendiri dan berjalan paralel, sehingga kegagalan atau
// timeout satu sumber tidak membuat sumber lain hilang secara senyap.
func (e *Engine) syncGroupsAndChannels(r *SessionRunner) {
	var wg sync.WaitGroup
	updated := make(chan bool, 2)

	wg.Add(1)
	go func() {
		defer wg.Done()
		ctx, cancel := context.WithTimeout(context.Background(), 45*time.Second)
		defer cancel()
		nodes, err := fetchCommunityTree(ctx, r.client, 10*time.Second)
		if err != nil {
			log.Printf("[%s] sync communities: %v", r.name, err)
			updated <- false
			return
		}
		persisted, _ := loadCommunityTree(e.cacheDB, r.name)
		nodes = mergePersistedFallback(nodes, persisted)
		if err := persistCommunityTree(e.cacheDB, r.name, nodes); err != nil {
			log.Printf("[%s] persist community tree: %v", r.name, err)
			updated <- false
			return
		}
		updated <- true
	}()

	wg.Add(1)
	go func() {
		defer wg.Done()
		ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
		defer cancel()
		newsletters, err := r.client.GetSubscribedNewsletters(ctx)
		if err != nil {
			log.Printf("[%s] sync channels: %v", r.name, err)
			updated <- false
			return
		}
		seen := make(map[string]struct{}, len(newsletters))
		for _, nl := range newsletters {
			if nl == nil {
				continue
			}
			nid := nl.ID.ToNonAD().String()
			if nid == "" {
				continue
			}
			seen[nid] = struct{}{}
			nname := strings.TrimSpace(nl.ThreadMeta.Name.Text)
			if isPlaceholderName(nname, nid) {
				nname = neutralChannelLabel
			}
			_, _ = e.cacheDB.Exec(`
				INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body, is_channel)
				VALUES (?, ?, ?, 0, 0, '', 1)
				ON CONFLICT(session_name, chat_id) DO UPDATE SET
					name = CASE WHEN excluded.name = 'Saluran WhatsApp' AND chats.name NOT LIKE '%@%' AND chats.name != '' THEN chats.name ELSE excluded.name END,
					is_channel = 1
			`, r.name, nid, nname)
		}
		// Daftar langganan adalah otoritatif: channel yang sudah tidak
		// diikuti tidak boleh tetap tampil di tab Saluran.
		rows, qerr := e.cacheDB.Query(`SELECT chat_id FROM chats WHERE session_name = ? AND is_channel = 1`, r.name)
		if qerr == nil {
			var stale []string
			for rows.Next() {
				var id string
				if rows.Scan(&id) == nil {
					if _, ok := seen[id]; !ok {
						stale = append(stale, id)
					}
				}
			}
			rows.Close()
			for _, id := range stale {
				_, _ = e.cacheDB.Exec(`DELETE FROM chats WHERE session_name = ? AND chat_id = ? AND is_channel = 1`, r.name, id)
			}
		}
		updated <- true
	}()

	wg.Wait()
	close(updated)
	anyUpdated := false
	for u := range updated {
		anyUpdated = anyUpdated || u
	}
	if anyUpdated {
		e.broadcast(wsEnvelope{
			ID:      fmt.Sprintf("groups-%s-%d", r.name, time.Now().UnixNano()),
			Event:   "history.synced",
			Session: r.name,
			Payload: map[string]any{"status": "WORKING"},
		})
	}
}

// onNewsletterJoin/Leave menjaga daftar channel segar tanpa reconnect.
func (e *Engine) onNewsletterJoin(r *SessionRunner, evt *events.NewsletterJoin) {
	nid := evt.ID.ToNonAD().String()
	if nid == "" {
		return
	}
	nname := strings.TrimSpace(evt.ThreadMeta.Name.Text)
	if isPlaceholderName(nname, nid) {
		nname = neutralChannelLabel
	}
	_, _ = e.cacheDB.Exec(`
		INSERT INTO chats (session_name, chat_id, name, unread_count, last_message_ts, last_message_body, is_channel)
		VALUES (?, ?, ?, 0, 0, '', 1)
		ON CONFLICT(session_name, chat_id) DO UPDATE SET name = CASE WHEN excluded.name = 'Saluran WhatsApp' AND chats.name NOT LIKE '%@%' AND chats.name != '' THEN chats.name ELSE excluded.name END, is_channel = 1
	`, r.name, nid, nname)
	fields := map[string]any{"isChannel": true}
	if evt.ViewerMeta != nil {
		var mutedUntil int64
		if evt.ViewerMeta.Mute == types.NewsletterMuteOn {
			mutedUntil = -1
		}
		e.updateChatFlagColumns(r.name, nid, map[string]int64{"muted_until": mutedUntil})
		fields["mutedUntil"] = mutedUntil
	}
	e.broadcastChatState(r, nid, fields)
	e.broadcast(wsEnvelope{
		ID:      fmt.Sprintf("newsletter-join-%s-%d", r.name, time.Now().UnixNano()),
		Event:   "history.synced",
		Session: r.name,
		Payload: map[string]any{"status": "WORKING"},
	})
}

func (e *Engine) onNewsletterLeave(r *SessionRunner, evt *events.NewsletterLeave) {
	nid := evt.ID.ToNonAD().String()
	if nid == "" {
		return
	}
	_, _ = e.cacheDB.Exec(`DELETE FROM chats WHERE session_name = ? AND chat_id = ? AND is_channel = 1`, r.name, nid)
	e.broadcastChatState(r, nid, map[string]any{"isChannel": false})
	e.broadcast(wsEnvelope{
		ID:      fmt.Sprintf("newsletter-leave-%s-%d", r.name, time.Now().UnixNano()),
		Event:   "history.synced",
		Session: r.name,
		Payload: map[string]any{"status": "WORKING"},
	})
}
