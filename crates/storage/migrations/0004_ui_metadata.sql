-- F2-01: UI metadata, labels, media hub index, FTS5 search, and ephemeral/view-once columns.
-- Note: `messages.ack`, `messages.quoted_id`, and `app_settings` already exist from 0001/0003.

ALTER TABLE chats ADD COLUMN is_favorite INTEGER NOT NULL DEFAULT 0;
ALTER TABLE chats ADD COLUMN muted_until INTEGER;
ALTER TABLE chats ADD COLUMN is_locked INTEGER NOT NULL DEFAULT 0;
ALTER TABLE chats ADD COLUMN community_jid TEXT;
ALTER TABLE chats ADD COLUMN description TEXT;
ALTER TABLE chats ADD COLUMN participant_count INTEGER NOT NULL DEFAULT 0;

ALTER TABLE messages ADD COLUMN is_starred INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN file_name TEXT;
ALTER TABLE messages ADD COLUMN file_size INTEGER;
ALTER TABLE messages ADD COLUMN mime_type TEXT;
ALTER TABLE messages ADD COLUMN duration_s INTEGER;
ALTER TABLE messages ADD COLUMN is_view_once INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN expires_at INTEGER;

CREATE TABLE IF NOT EXISTS labels (
    id TEXT PRIMARY KEY NOT NULL,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    color_hex TEXT NOT NULL,
    is_local INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    UNIQUE(account_id, name)
);

CREATE TABLE IF NOT EXISTS chat_labels (
    account_id TEXT NOT NULL,
    chat_id TEXT NOT NULL,
    label_id TEXT NOT NULL REFERENCES labels(id) ON DELETE CASCADE,
    assigned_at INTEGER NOT NULL,
    PRIMARY KEY (account_id, chat_id, label_id)
);

CREATE INDEX IF NOT EXISTS idx_labels_account
    ON labels(account_id, created_at ASC);

CREATE INDEX IF NOT EXISTS idx_chat_labels_account_label
    ON chat_labels(account_id, label_id);

CREATE INDEX IF NOT EXISTS idx_messages_account_type_ts
    ON messages(account_id, msg_type, timestamp DESC);

CREATE INDEX IF NOT EXISTS idx_messages_expires_at
    ON messages(expires_at) WHERE expires_at IS NOT NULL;

CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    account_id UNINDEXED,
    message_id UNINDEXED,
    chat_id UNINDEXED,
    body,
    tokenize='unicode61'
);

-- Backfill existing messages into FTS5 index when upgrading from legacy 0001..0003 DBs.
INSERT INTO messages_fts (account_id, message_id, chat_id, body)
SELECT account_id, message_id, chat_id, body
FROM messages
WHERE is_view_once = 0;

CREATE TRIGGER IF NOT EXISTS trg_messages_fts_ai AFTER INSERT ON messages
WHEN new.is_view_once = 0
BEGIN
    INSERT INTO messages_fts (account_id, message_id, chat_id, body)
    VALUES (new.account_id, new.message_id, new.chat_id, new.body);
END;

CREATE TRIGGER IF NOT EXISTS trg_messages_fts_ad AFTER DELETE ON messages
BEGIN
    DELETE FROM messages_fts
    WHERE account_id = old.account_id AND message_id = old.message_id;
END;

CREATE TRIGGER IF NOT EXISTS trg_messages_fts_au AFTER UPDATE OF body, is_revoked, is_view_once ON messages
BEGIN
    DELETE FROM messages_fts
    WHERE account_id = old.account_id AND message_id = old.message_id;
    INSERT INTO messages_fts (account_id, message_id, chat_id, body)
    SELECT new.account_id, new.message_id, new.chat_id, new.body
    WHERE new.is_view_once = 0 AND new.is_revoked = 0;
END;
