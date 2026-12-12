package main

// Identity layer (issue 1+2): LID <-> phone-number (PN) resolution and
// contact-name priority.
//
// WhatsApp increasingly addresses users by an opaque LID JID
// (user@lid / user@hosted.lid) instead of their phone-number JID
// (number@s.whatsapp.net). The LID user-part is NOT a phone number and must
// never be formatted or displayed as one. This file is the single place that
//   - records LID<->PN mappings from every source whatsmeow exposes
//     (MessageSource SenderAlt/RecipientAlt, HistorySync
//     PhoneNumberToLidMappings / InlineContacts / Conversation PnJID+LidJID,
//     group participants, contact/push-name events),
//   - canonicalizes user JIDs to the PN form when a mapping is known
//     (falling back to the LID form, which stays valid for sending),
//   - resolves display names with saved-contact priority:
//     FullName > FirstName > conversation fallback (real names only) >
//     BusinessName > PushName > formatted PN > redacted phone > neutral
//     label, looking contacts up under BOTH identities,
//   - merges/heals cache rows that were stored under the LID form or with
//     digit-placeholder names before this layer existed.

import (
	"context"
	"fmt"
	"strings"
	"time"

	waHistorySync "go.mau.fi/whatsmeow/proto/waHistorySync"
	"go.mau.fi/whatsmeow/types"
	"go.mau.fi/whatsmeow/types/events"
)

const (
	neutralUserLabel    = "Pengguna WhatsApp"
	neutralGroupLabel   = "Grup"
	neutralChannelLabel = "Saluran WhatsApp"
)

// isPNServer reports whether the JID server carries a real phone number in
// its user-part.
func isPNServer(server string) bool {
	switch server {
	case types.DefaultUserServer, types.LegacyUserServer, types.HostedServer:
		return true
	}
	return false
}

// isLIDServer reports whether the JID server is an opaque LID identity.
func isLIDServer(server string) bool {
	return server == types.HiddenUserServer || server == types.HostedLIDServer
}

func isUserServer(server string) bool {
	return isPNServer(server) || isLIDServer(server)
}

// parseNormalizedJID parses a JID string and normalizes it: legacy @c.us
// becomes @s.whatsapp.net and any device/agent part is stripped. A bare
// digit string is treated as a phone number. ok=false for unparsable input.
func parseNormalizedJID(raw string) (types.JID, bool) {
	clean := strings.TrimSpace(raw)
	if clean == "" {
		return types.EmptyJID, false
	}
	if !strings.Contains(clean, "@") {
		digits := strings.TrimPrefix(clean, "+")
		if digits == "" || !isAllDigits(digits) {
			return types.EmptyJID, false
		}
		return types.NewJID(digits, types.DefaultUserServer), true
	}
	clean = strings.Replace(clean, "@"+types.LegacyUserServer, "@"+types.DefaultUserServer, 1)
	jid, err := types.ParseJID(clean)
	if err != nil || jid.User == "" || jid.Server == "" {
		return types.EmptyJID, false
	}
	return jid.ToNonAD(), true
}

// normalizeJIDString returns the normalized string form, or the trimmed
// input when it cannot be parsed.
func normalizeJIDString(raw string) string {
	if jid, ok := parseNormalizedJID(raw); ok {
		return jid.String()
	}
	return strings.TrimSpace(raw)
}

func isAllDigits(s string) bool {
	if s == "" {
		return false
	}
	for _, c := range s {
		if c < '0' || c > '9' {
			return false
		}
	}
	return true
}

func digitsOnly(s string) string {
	var b strings.Builder
	for _, c := range s {
		if c >= '0' && c <= '9' {
			b.WriteRune(c)
		}
	}
	return b.String()
}

// isPlaceholderName reports whether a stored/fallback "name" carries no real
// name information: empty, a raw JID, the chat id itself, a bare digit /
// phone-formatted string, or one of our neutral labels. Placeholder names
// must never win over a real name and must never be shown as a contact name
// when a better resolution exists.
func isPlaceholderName(name, chatID string) bool {
	n := strings.TrimSpace(name)
	if n == "" {
		return true
	}
	if chatID != "" && n == strings.TrimSpace(chatID) {
		return true
	}
	switch n {
	case neutralUserLabel, neutralGroupLabel, neutralChannelLabel, "Kontak", "Status":
		return true
	}
	if strings.Contains(n, "@") {
		return true
	}
	// Phone/digit-only strings: digits plus phone punctuation, >=5 digits.
	digits := 0
	for _, c := range n {
		switch {
		case c >= '0' && c <= '9':
			digits++
		case c == '+' || c == ' ' || c == '-' || c == '(' || c == ')' || c == '.':
		default:
			return false
		}
	}
	return digits >= 5
}

// formatPhoneFromJID formats a phone-number JID for display. It returns ""
// for every non-PN identity (LID, group, newsletter, broadcast, bot, ...)
// so an opaque LID user-part can never masquerade as a phone number —
// including LIDs that happen to start with the Indonesian country code 62.
func formatPhoneFromJID(jid string) string {
	parsed, ok := parseNormalizedJID(jid)
	if !ok || !isPNServer(parsed.Server) {
		return ""
	}
	user := parsed.User
	if !isAllDigits(user) {
		return ""
	}
	if strings.HasPrefix(user, "62") && len(user) >= 10 && len(user) <= 15 {
		rest := user[2:]
		// Indonesian mobile grouping: +62 812-3456-7890
		switch {
		case len(rest) > 7:
			return fmt.Sprintf("+62 %s-%s-%s", rest[:3], rest[3:7], rest[7:])
		case len(rest) > 3:
			return fmt.Sprintf("+62 %s-%s", rest[:3], rest[3:])
		default:
			return "+62 " + rest
		}
	}
	return "+" + user
}

// userIdentity is the resolved identity of one WhatsApp user. Canon is the
// JID form used as chat/sender id everywhere downstream: the PN form when
// known, otherwise the LID form.
type userIdentity struct {
	Canon string
	PN    string // "" when unknown
	LID   string // "" when unknown
}

func (id userIdentity) phone() string {
	if id.PN == "" {
		return ""
	}
	return formatPhoneFromJID(id.PN)
}

// lookupMapping resolves the alternate identity for a user JID using the
// engine cache table first and whatsmeow's own LID store second (persisting
// store hits into the cache table).
func (e *Engine) lookupMapping(r *SessionRunner, jid types.JID) userIdentity {
	id := userIdentity{Canon: jid.String()}
	if isPNServer(jid.Server) {
		pn := types.NewJID(jid.User, types.DefaultUserServer)
		id.PN = pn.String()
		id.Canon = id.PN
		if e.cacheDB != nil && r != nil {
			var lid string
			if err := e.cacheDB.QueryRow(
				`SELECT lid_jid FROM lid_mappings WHERE session_name = ? AND pn_jid = ?`,
				r.name, id.PN).Scan(&lid); err == nil && lid != "" {
				id.LID = lid
				return id
			}
		}
		if r != nil && r.client != nil && r.client.Store != nil && r.client.Store.LIDs != nil {
			if lid, err := r.client.Store.LIDs.GetLIDForPN(context.Background(), pn); err == nil && !lid.IsEmpty() {
				id.LID = types.NewJID(lid.User, types.HiddenUserServer).String()
				e.storeMappingRow(r.name, id.LID, id.PN)
			}
		}
		return id
	}
	if isLIDServer(jid.Server) {
		lid := types.NewJID(jid.User, types.HiddenUserServer)
		id.LID = lid.String()
		id.Canon = jid.String()
		if e.cacheDB != nil && r != nil {
			var pn string
			if err := e.cacheDB.QueryRow(
				`SELECT pn_jid FROM lid_mappings WHERE session_name = ? AND lid_jid = ?`,
				r.name, id.LID).Scan(&pn); err == nil && pn != "" {
				id.PN = pn
				id.Canon = pn
				return id
			}
		}
		if r != nil && r.client != nil && r.client.Store != nil && r.client.Store.LIDs != nil {
			if pn, err := r.client.Store.LIDs.GetPNForLID(context.Background(), lid); err == nil && !pn.IsEmpty() {
				id.PN = types.NewJID(pn.User, types.DefaultUserServer).String()
				id.Canon = id.PN
				e.storeMappingRow(r.name, id.LID, id.PN)
			}
		}
		return id
	}
	return id
}

// resolveIdentity canonicalizes any raw JID string. Non-user JIDs
// (group/newsletter/broadcast) are only normalized.
func (e *Engine) resolveIdentity(r *SessionRunner, raw string) userIdentity {
	jid, ok := parseNormalizedJID(raw)
	if !ok {
		return userIdentity{Canon: strings.TrimSpace(raw)}
	}
	if !isUserServer(jid.Server) {
		return userIdentity{Canon: jid.String()}
	}
	return e.lookupMapping(r, jid)
}

// canonicalChatID returns the downstream chat id for a raw chat JID.
func (e *Engine) canonicalChatID(r *SessionRunner, raw string) string {
	if strings.TrimSpace(raw) == "status@broadcast" {
		return "status@broadcast"
	}
	return e.resolveIdentity(r, raw).Canon
}

func (e *Engine) storeMappingRow(sessionName, lid, pn string) {
	if e.cacheDB == nil || lid == "" || pn == "" {
		return
	}
	_, _ = e.cacheDB.Exec(`
		INSERT INTO lid_mappings (session_name, lid_jid, pn_jid, updated_at)
		VALUES (?, ?, ?, ?)
		ON CONFLICT(session_name, lid_jid) DO UPDATE SET
			pn_jid = excluded.pn_jid, updated_at = excluded.updated_at
	`, sessionName, lid, pn, time.Now().Unix())
}

// recordLIDMapping persists a learned LID<->PN pair in the engine cache and
// in whatsmeow's LID store, then merges any cache rows still keyed by the
// LID form into the PN form.
func (e *Engine) recordLIDMapping(r *SessionRunner, lidRaw, pnRaw string) {
	if r == nil {
		return
	}
	lidJID, lok := parseNormalizedJID(lidRaw)
	pnJID, pok := parseNormalizedJID(pnRaw)
	if !lok || !pok || !isLIDServer(lidJID.Server) || !isPNServer(pnJID.Server) {
		return
	}
	lid := types.NewJID(lidJID.User, types.HiddenUserServer)
	pn := types.NewJID(pnJID.User, types.DefaultUserServer)
	e.storeMappingRow(r.name, lid.String(), pn.String())
	if r.client != nil && r.client.Store != nil && r.client.Store.LIDs != nil {
		_ = r.client.Store.LIDs.PutLIDMapping(context.Background(), lid, pn)
	}
	e.mergeChatIdentity(r.name, lid.String(), pn.String())
	// Also merge the hosted.lid spelling if rows were stored under it.
	if lidJID.Server == types.HostedLIDServer {
		e.mergeChatIdentity(r.name, lidJID.String(), pn.String())
	}
}

// recordAltPair records a mapping when a and b are the LID/PN forms of the
// same user (e.g. MessageSource.Sender + SenderAlt).
func (e *Engine) recordAltPair(r *SessionRunner, a, b types.JID) {
	if a.IsEmpty() || b.IsEmpty() {
		return
	}
	switch {
	case isLIDServer(a.Server) && isPNServer(b.Server):
		e.recordLIDMapping(r, a.String(), b.String())
	case isPNServer(a.Server) && isLIDServer(b.Server):
		e.recordLIDMapping(r, b.String(), a.String())
	}
}

func (e *Engine) recordAltPairStrings(r *SessionRunner, a, b string) {
	aj, aok := parseNormalizedJID(a)
	bj, bok := parseNormalizedJID(b)
	if aok && bok {
		e.recordAltPair(r, aj, bj)
	}
}

// mergeChatIdentity rekeys cache rows from the LID chat id to the PN chat
// id, merging into an existing PN row when both exist. Message rows keep
// their ids; only their chat/from/to references move.
func (e *Engine) mergeChatIdentity(sessionName, lid, pn string) {
	if e.cacheDB == nil || lid == "" || pn == "" || lid == pn {
		return
	}
	var lidExists int
	if err := e.cacheDB.QueryRow(
		`SELECT COUNT(*) FROM chats WHERE session_name = ? AND chat_id = ?`,
		sessionName, lid).Scan(&lidExists); err != nil || lidExists == 0 {
		// No LID chat row: still move stray messages if any exist.
		_, _ = e.cacheDB.Exec(
			`UPDATE messages SET chat_id = ? WHERE session_name = ? AND chat_id = ?`,
			pn, sessionName, lid)
		return
	}
	var pnExists int
	_ = e.cacheDB.QueryRow(
		`SELECT COUNT(*) FROM chats WHERE session_name = ? AND chat_id = ?`,
		sessionName, pn).Scan(&pnExists)

	if pnExists == 0 {
		_, _ = e.cacheDB.Exec(
			`UPDATE chats SET chat_id = ? WHERE session_name = ? AND chat_id = ?`,
			pn, sessionName, lid)
	} else {
		// Merge flags/metadata into the PN row, preferring real names and
		// the newest last-message preview, then drop the LID row.
		var lidName, lidBody, pnName, pnBody string
		var lidUnread, lidTS, lidArch, lidPin, lidChan int64
		var pnUnread, pnTS, pnArch, pnPin, pnChan int64
		_ = e.cacheDB.QueryRow(`
			SELECT name, unread_count, last_message_ts, last_message_body, is_archived, is_pinned, is_channel
			FROM chats WHERE session_name = ? AND chat_id = ?`, sessionName, lid).
			Scan(&lidName, &lidUnread, &lidTS, &lidBody, &lidArch, &lidPin, &lidChan)
		_ = e.cacheDB.QueryRow(`
			SELECT name, unread_count, last_message_ts, last_message_body, is_archived, is_pinned, is_channel
			FROM chats WHERE session_name = ? AND chat_id = ?`, sessionName, pn).
			Scan(&pnName, &pnUnread, &pnTS, &pnBody, &pnArch, &pnPin, &pnChan)

		name := pnName
		if isPlaceholderName(name, pn) && !isPlaceholderName(lidName, lid) {
			name = lidName
		}
		body, ts := pnBody, pnTS
		if lidTS > pnTS {
			body, ts = lidBody, lidTS
		}
		unread := pnUnread
		if lidUnread > unread {
			unread = lidUnread
		}
		_, _ = e.cacheDB.Exec(`
			UPDATE chats SET name = ?, unread_count = ?, last_message_ts = ?,
				last_message_body = ?, is_archived = MAX(is_archived, ?),
				is_pinned = MAX(is_pinned, ?), is_channel = MAX(is_channel, ?)
			WHERE session_name = ? AND chat_id = ?`,
			name, unread, ts, body, lidArch, lidPin, lidChan, sessionName, pn)
		_, _ = e.cacheDB.Exec(
			`DELETE FROM chats WHERE session_name = ? AND chat_id = ?`, sessionName, lid)
	}
	_, _ = e.cacheDB.Exec(
		`UPDATE messages SET chat_id = ? WHERE session_name = ? AND chat_id = ?`,
		pn, sessionName, lid)
	_, _ = e.cacheDB.Exec(
		`UPDATE messages SET from_jid = ? WHERE session_name = ? AND from_jid = ?`,
		pn, sessionName, lid)
	_, _ = e.cacheDB.Exec(
		`UPDATE messages SET to_jid = ? WHERE session_name = ? AND to_jid = ?`,
		pn, sessionName, lid)
}

// --- Contact names -------------------------------------------------------

type contactNames struct {
	Full     string
	First    string
	Business string
	Push     string
	Redacted string
}

func (c *contactNames) mergeFrom(other contactNames) {
	if c.Full == "" {
		c.Full = other.Full
	}
	if c.First == "" {
		c.First = other.First
	}
	if c.Business == "" {
		c.Business = other.Business
	}
	if c.Push == "" {
		c.Push = other.Push
	}
	if c.Redacted == "" {
		c.Redacted = other.Redacted
	}
}

// upsertContactNames merges non-empty name fields for one JID into the
// engine contact cache. Empty fields never erase known names here; explicit
// removal goes through clearSavedContactName.
func (e *Engine) upsertContactNames(sessionName, jidRaw string, cn contactNames) {
	if e.cacheDB == nil {
		return
	}
	jid, ok := parseNormalizedJID(jidRaw)
	if !ok || !isUserServer(jid.Server) {
		return
	}
	// Store under the canonical server spelling for the identity kind so
	// lookups by either spelling hit.
	key := jid.String()
	if isLIDServer(jid.Server) {
		key = types.NewJID(jid.User, types.HiddenUserServer).String()
	} else if isPNServer(jid.Server) {
		key = types.NewJID(jid.User, types.DefaultUserServer).String()
	}
	_, _ = e.cacheDB.Exec(`
		INSERT INTO contact_names (session_name, jid, full_name, first_name, business_name, push_name, redacted_phone, updated_at)
		VALUES (?, ?, ?, ?, ?, ?, ?, ?)
		ON CONFLICT(session_name, jid) DO UPDATE SET
			full_name = CASE WHEN excluded.full_name != '' THEN excluded.full_name ELSE contact_names.full_name END,
			first_name = CASE WHEN excluded.first_name != '' THEN excluded.first_name ELSE contact_names.first_name END,
			business_name = CASE WHEN excluded.business_name != '' THEN excluded.business_name ELSE contact_names.business_name END,
			push_name = CASE WHEN excluded.push_name != '' THEN excluded.push_name ELSE contact_names.push_name END,
			redacted_phone = CASE WHEN excluded.redacted_phone != '' THEN excluded.redacted_phone ELSE contact_names.redacted_phone END,
			updated_at = excluded.updated_at
	`, sessionName, key, cn.Full, cn.First, cn.Business, cn.Push, cn.Redacted, time.Now().Unix())
}

func (e *Engine) clearSavedContactName(sessionName, jidRaw string) {
	if e.cacheDB == nil {
		return
	}
	jid, ok := parseNormalizedJID(jidRaw)
	if !ok {
		return
	}
	_, _ = e.cacheDB.Exec(`
		UPDATE contact_names SET full_name = '', first_name = '', updated_at = ?
		WHERE session_name = ? AND jid = ?`, time.Now().Unix(), sessionName, jid.String())
}

// lookupContactNames gathers name fields for both identities of a user,
// from the engine cache and whatsmeow's contact store.
func (e *Engine) lookupContactNames(r *SessionRunner, id userIdentity) contactNames {
	var out contactNames
	if r == nil {
		return out
	}
	keys := []string{}
	for _, k := range []string{id.PN, id.LID, id.Canon} {
		if k == "" {
			continue
		}
		seen := false
		for _, existing := range keys {
			if existing == k {
				seen = true
			}
		}
		if !seen {
			keys = append(keys, k)
		}
	}
	if e.cacheDB != nil {
		for _, k := range keys {
			var cn contactNames
			err := e.cacheDB.QueryRow(`
				SELECT full_name, first_name, business_name, push_name, redacted_phone
				FROM contact_names WHERE session_name = ? AND jid = ?`, r.name, k).
				Scan(&cn.Full, &cn.First, &cn.Business, &cn.Push, &cn.Redacted)
			if err == nil {
				out.mergeFrom(cn)
			}
		}
	}
	if r.client != nil && r.client.Store != nil && r.client.Store.Contacts != nil {
		for _, k := range keys {
			jid, ok := parseNormalizedJID(k)
			if !ok {
				continue
			}
			info, err := r.client.Store.Contacts.GetContact(context.Background(), jid)
			if err != nil || !info.Found {
				continue
			}
			out.mergeFrom(contactNames{
				Full:     info.FullName,
				First:    info.FirstName,
				Business: info.BusinessName,
				Push:     info.PushName,
				Redacted: info.RedactedPhone,
			})
		}
	}
	return out
}

// pickDisplayName applies the name priority for one user identity.
func pickDisplayName(id userIdentity, cn contactNames, fallback string) string {
	for _, candidate := range []string{cn.Full, cn.First} {
		if !isPlaceholderName(candidate, id.Canon) {
			return strings.TrimSpace(candidate)
		}
	}
	// A real conversation/contact fallback (e.g. the name WhatsApp itself
	// attached to the thread) beats push/business names, but a digit/JID
	// fallback never beats anything.
	if !isPlaceholderName(fallback, id.Canon) {
		return strings.TrimSpace(fallback)
	}
	for _, candidate := range []string{cn.Business, cn.Push} {
		if !isPlaceholderName(candidate, id.Canon) {
			return strings.TrimSpace(candidate)
		}
	}
	if phone := id.phone(); phone != "" {
		return phone
	}
	if strings.TrimSpace(cn.Redacted) != "" {
		return strings.TrimSpace(cn.Redacted)
	}
	return neutralUserLabel
}

// resolveChatName returns the display name for a chat/sender id. Saved
// contact names always win over digit placeholders; unknown LID users get a
// neutral label instead of fake digits.
func (e *Engine) resolveChatName(r *SessionRunner, chatID, fallback string) string {
	jid, ok := parseNormalizedJID(chatID)
	if !ok {
		if !isPlaceholderName(fallback, chatID) {
			return strings.TrimSpace(fallback)
		}
		return neutralUserLabel
	}
	switch jid.Server {
	case types.GroupServer:
		if !isPlaceholderName(fallback, chatID) {
			return strings.TrimSpace(fallback)
		}
		return neutralGroupLabel
	case types.NewsletterServer:
		if !isPlaceholderName(fallback, chatID) {
			return strings.TrimSpace(fallback)
		}
		return neutralChannelLabel
	case types.BroadcastServer:
		if jid.User == "status" {
			return "Status"
		}
		if !isPlaceholderName(fallback, chatID) {
			return strings.TrimSpace(fallback)
		}
		return "Broadcast"
	}
	if !isUserServer(jid.Server) {
		if !isPlaceholderName(fallback, chatID) {
			return strings.TrimSpace(fallback)
		}
		return neutralUserLabel
	}
	id := e.lookupMapping(r, jid)
	cn := e.lookupContactNames(r, id)
	return pickDisplayName(id, cn, fallback)
}

// resolveSenderDisplay resolves a message sender to (canonical JID, display
// name, display phone). Phone is empty when only an unmapped LID is known
// (or the redacted form when WhatsApp provided one).
func (e *Engine) resolveSenderDisplay(r *SessionRunner, rawJID, fallbackName string) (string, string, string) {
	id := e.resolveIdentity(r, rawJID)
	cn := e.lookupContactNames(r, id)
	name := pickDisplayName(id, cn, fallbackName)
	phone := id.phone()
	if phone == "" && strings.TrimSpace(cn.Redacted) != "" {
		phone = strings.TrimSpace(cn.Redacted)
	}
	// Avoid showing the same string twice as name + phone in group
	// headers: when the name itself fell back to the formatted number,
	// the separate phone field stays empty.
	if name == phone {
		phone = ""
	}
	return id.Canon, name, phone
}

// resolveQuotedSender turns a stored quoted-sender value (raw JID from new
// data, +digits from old data) into a display name without ever presenting
// LID digits as a phone number.
func (e *Engine) resolveQuotedSender(r *SessionRunner, raw string) string {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" {
		return ""
	}
	if strings.Contains(trimmed, "@") {
		return e.resolveChatName(r, trimmed, "")
	}
	if isPlaceholderName(trimmed, "") {
		digits := digitsOnly(trimmed)
		// Old rows stored +<user-part> with no server. If those digits are
		// a known LID, resolve through the mapping; otherwise treat them
		// as a phone number (the pre-LID behaviour).
		if r != nil && e.cacheDB != nil {
			var pn string
			lid := digits + "@" + types.HiddenUserServer
			if err := e.cacheDB.QueryRow(
				`SELECT pn_jid FROM lid_mappings WHERE session_name = ? AND lid_jid = ?`,
				r.name, lid).Scan(&pn); err == nil && pn != "" {
				return e.resolveChatName(r, pn, "")
			}
			// Known LID without a PN mapping must not show as a number.
			var known int
			_ = e.cacheDB.QueryRow(
				`SELECT COUNT(*) FROM contact_names WHERE session_name = ? AND jid = ?`,
				r.name, lid).Scan(&known)
			if known > 0 {
				return e.resolveChatName(r, lid, "")
			}
		}
		if formatted := formatPhoneFromJID(digits + "@" + types.DefaultUserServer); formatted != "" {
			// Prefer a saved name for that number when available.
			if name := e.resolveChatName(r, digits+"@"+types.DefaultUserServer, ""); name != formatted && name != neutralUserLabel {
				return name
			}
			return formatted
		}
		return neutralUserLabel
	}
	return trimmed
}

// normalizeReplyParticipant converts a reply participant value into a JID
// string when it recognizably is one (raw JID or +digits). Display names
// are passed through unchanged for the reply layer to handle.
func normalizeReplyParticipant(raw string) string {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" {
		return ""
	}
	if strings.Contains(trimmed, "@") {
		return normalizeJIDString(trimmed)
	}
	if isPlaceholderName(trimmed, "") {
		return digitsOnly(trimmed) + "@" + types.DefaultUserServer
	}
	return trimmed
}

// --- Ingest: history sync + events ---------------------------------------

// ingestHistoryIdentity records every identity/name source carried by a
// HistorySync payload before conversations/messages are stored, so those
// rows are canonical from the start.
func (e *Engine) ingestHistoryIdentity(r *SessionRunner, data *waHistorySync.HistorySync) {
	if r == nil || data == nil {
		return
	}
	for _, m := range data.GetPhoneNumberToLidMappings() {
		e.recordLIDMapping(r, m.GetLidJID(), m.GetPnJID())
	}
	for _, c := range data.GetInlineContacts() {
		e.recordAltPairStrings(r, c.GetPnJID(), c.GetLidJID())
		cn := contactNames{Full: c.GetFullName(), First: c.GetFirstName()}
		if cn.Full != "" || cn.First != "" {
			if c.GetPnJID() != "" {
				e.upsertContactNames(r.name, c.GetPnJID(), cn)
			}
			if c.GetLidJID() != "" {
				e.upsertContactNames(r.name, c.GetLidJID(), cn)
			}
		}
	}
	for _, p := range data.GetPushnames() {
		if p.GetID() != "" && p.GetPushname() != "" {
			e.upsertContactNames(r.name, p.GetID(), contactNames{Push: p.GetPushname()})
		}
	}
	for _, conv := range data.GetConversations() {
		e.recordAltPairStrings(r, conv.GetPnJID(), conv.GetLidJID())
		e.recordAltPairStrings(r, conv.GetID(), conv.GetLidJID())
		e.recordAltPairStrings(r, conv.GetID(), conv.GetPnJID())
	}
}

// refreshContactsFromStore pulls the full saved-contact list from
// whatsmeow's store. This is essential after the critical_unblock_low
// app-state full sync, which writes contacts straight into the store
// without emitting per-contact events.
func (e *Engine) refreshContactsFromStore(r *SessionRunner) int {
	if r == nil || r.client == nil || r.client.Store == nil || r.client.Store.Contacts == nil {
		return 0
	}
	contacts, err := r.client.Store.Contacts.GetAllContacts(context.Background())
	if err != nil {
		return 0
	}
	updated := 0
	for jid, info := range contacts {
		if !info.Found {
			continue
		}
		cn := contactNames{
			Full:     info.FullName,
			First:    info.FirstName,
			Business: info.BusinessName,
			Push:     info.PushName,
			Redacted: info.RedactedPhone,
		}
		if cn == (contactNames{}) {
			continue
		}
		e.upsertContactNames(r.name, jid.ToNonAD().String(), cn)
		updated++
	}
	return updated
}

func (e *Engine) broadcastHistorySynced(r *SessionRunner) {
	e.broadcast(wsEnvelope{
		ID:      fmt.Sprintf("identity-%s-%d", r.name, time.Now().UnixNano()),
		Event:   "history.synced",
		Session: r.name,
		Payload: map[string]any{"status": "WORKING"},
	})
}

// healIdentityCache merges LID-keyed chats whose PN is now known and
// rewrites digit-placeholder chat/sender names using current contact data.
// Returns true when anything changed.
func (e *Engine) healIdentityCache(r *SessionRunner) bool {
	if r == nil || e.cacheDB == nil {
		return false
	}
	changed := false

	// 1. Merge LID chats with a known PN.
	rows, err := e.cacheDB.Query(`
		SELECT chat_id FROM chats
		WHERE session_name = ? AND (chat_id LIKE '%@lid' OR chat_id LIKE '%@hosted.lid')`, r.name)
	if err == nil {
		var lidChats []string
		for rows.Next() {
			var id string
			if rows.Scan(&id) == nil {
				lidChats = append(lidChats, id)
			}
		}
		rows.Close()
		for _, lidChat := range lidChats {
			id := e.resolveIdentity(r, lidChat)
			if id.PN != "" {
				e.mergeChatIdentity(r.name, lidChat, id.PN)
				changed = true
			}
		}
	}

	// 2. Refresh chat names (saved name wins, placeholders heal).
	rows, err = e.cacheDB.Query(
		`SELECT chat_id, name FROM chats WHERE session_name = ?`, r.name)
	if err == nil {
		type chatRow struct{ id, name string }
		var chats []chatRow
		for rows.Next() {
			var cr chatRow
			if rows.Scan(&cr.id, &cr.name) == nil {
				chats = append(chats, cr)
			}
		}
		rows.Close()
		for _, cr := range chats {
			resolved := e.resolveChatName(r, cr.id, cr.name)
			// Never replace a real stored group/channel name with a
			// neutral label just because this pass has no fallback.
			if isPlaceholderName(resolved, cr.id) && !isPlaceholderName(cr.name, cr.id) {
				continue
			}
			if resolved != cr.name {
				_, _ = e.cacheDB.Exec(
					`UPDATE chats SET name = ? WHERE session_name = ? AND chat_id = ?`,
					resolved, r.name, cr.id)
				changed = true
			}
		}
	}

	// 3. Refresh frozen sender name/phone per distinct sender JID.
	rows, err = e.cacheDB.Query(`
		SELECT DISTINCT from_jid FROM messages
		WHERE session_name = ? AND from_me = 0 AND from_jid != ''`, r.name)
	if err == nil {
		var senders []string
		for rows.Next() {
			var s string
			if rows.Scan(&s) == nil {
				senders = append(senders, s)
			}
		}
		rows.Close()
		for _, sender := range senders {
			jid, ok := parseNormalizedJID(sender)
			if !ok || !isUserServer(jid.Server) {
				continue
			}
			_, name, phone := e.resolveSenderDisplay(r, sender, "")
			res, _ := e.cacheDB.Exec(`
				UPDATE messages SET sender_name = ?, sender_phone = ?
				WHERE session_name = ? AND from_jid = ? AND from_me = 0
				  AND (sender_name != ? OR sender_phone != ?)`,
				name, phone, r.name, sender, name, phone)
			if res != nil {
				if n, _ := res.RowsAffected(); n > 0 {
					changed = true
				}
			}
		}
	}
	return changed
}

// refreshIdentityAndHeal is the post-connect / post-app-state-sync pass:
// learn own mapping, pull saved contacts, heal cache, notify the UI.
func (e *Engine) refreshIdentityAndHeal(r *SessionRunner) {
	if r == nil {
		return
	}
	if r.client != nil && r.client.Store != nil && r.client.Store.ID != nil && !r.client.Store.LID.IsEmpty() {
		e.recordLIDMapping(r, r.client.Store.LID.String(), r.client.Store.ID.ToNonAD().String())
	}
	e.refreshContactsFromStore(r)
	if e.healIdentityCache(r) {
		e.broadcastHistorySynced(r)
	}
}

func (e *Engine) onContactEvent(r *SessionRunner, evt *events.Contact) {
	if evt == nil {
		return
	}
	jidStr := evt.JID.ToNonAD().String()
	if evt.Action == nil {
		e.clearSavedContactName(r.name, jidStr)
	} else {
		e.recordAltPairStrings(r, evt.Action.GetPnJID(), evt.Action.GetLidJID())
		e.recordAltPairStrings(r, jidStr, evt.Action.GetLidJID())
		e.recordAltPairStrings(r, jidStr, evt.Action.GetPnJID())
		cn := contactNames{Full: evt.Action.GetFullName(), First: evt.Action.GetFirstName()}
		e.upsertContactNames(r.name, jidStr, cn)
		if evt.Action.GetPnJID() != "" {
			e.upsertContactNames(r.name, evt.Action.GetPnJID(), cn)
		}
		if evt.Action.GetLidJID() != "" {
			e.upsertContactNames(r.name, evt.Action.GetLidJID(), cn)
		}
	}
	e.healIdentityCache(r)
	e.broadcastHistorySynced(r)
}

func (e *Engine) onPushNameEvent(r *SessionRunner, evt *events.PushName) {
	if evt == nil || evt.NewPushName == "" {
		return
	}
	e.recordAltPair(r, evt.JID, evt.JIDAlt)
	e.upsertContactNames(r.name, evt.JID.ToNonAD().String(), contactNames{Push: evt.NewPushName})
	if !evt.JIDAlt.IsEmpty() {
		e.upsertContactNames(r.name, evt.JIDAlt.ToNonAD().String(), contactNames{Push: evt.NewPushName})
	}
	e.healIdentityCache(r)
	e.broadcastHistorySynced(r)
}

func (e *Engine) onBusinessNameEvent(r *SessionRunner, evt *events.BusinessName) {
	if evt == nil || evt.NewBusinessName == "" {
		return
	}
	e.upsertContactNames(r.name, evt.JID.ToNonAD().String(), contactNames{Business: evt.NewBusinessName})
	e.healIdentityCache(r)
	e.broadcastHistorySynced(r)
}
