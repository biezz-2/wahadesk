-- WahaDesk v0.2 initial SQLite cache schema (PRD Bagian 10)
-- All secrets live exclusively in OS Keyring; never stored in SQLite.

CREATE TABLE IF NOT EXISTS waha_instances (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    base_url TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('local', 'remote')),
    keyring_entry TEXT NOT NULL,
    custom_ca_pem_path TEXT,
    active INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS accounts (
    id TEXT PRIMARY KEY NOT NULL,
    instance_id TEXT NOT NULL REFERENCES waha_instances(id) ON DELETE CASCADE,
    session_name TEXT NOT NULL,
    me_id TEXT,
    display_name TEXT,
    status TEXT NOT NULL,
    engine_name TEXT,
    read_only INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL,
    UNIQUE(instance_id, session_name)
);

-- Enforce one WhatsApp number (`me_id`) cannot bind to two instances simultaneously (FR-010).
CREATE UNIQUE INDEX IF NOT EXISTS idx_accounts_unique_me_id
    ON accounts(me_id)
    WHERE me_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS chats (
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    chat_id TEXT NOT NULL,
    name TEXT NOT NULL,
    unread_count INTEGER NOT NULL DEFAULT 0,
    last_message_ts INTEGER,
    last_message_preview TEXT,
    picture_ref TEXT,
    PRIMARY KEY (account_id, chat_id)
);

CREATE INDEX IF NOT EXISTS idx_chats_account_last_ts
    ON chats(account_id, last_message_ts DESC);

CREATE TABLE IF NOT EXISTS messages (
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    message_id TEXT NOT NULL,
    chat_id TEXT NOT NULL,
    direction TEXT NOT NULL CHECK (direction IN ('inbound', 'outbound')),
    msg_type TEXT NOT NULL DEFAULT 'text',
    body TEXT NOT NULL,
    media_ref TEXT,
    ack INTEGER NOT NULL DEFAULT 0,
    timestamp INTEGER NOT NULL,
    is_edited INTEGER NOT NULL DEFAULT 0,
    is_revoked INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account_id, message_id)
);

CREATE INDEX IF NOT EXISTS idx_messages_account_chat_ts
    ON messages(account_id, chat_id, timestamp DESC);

CREATE TABLE IF NOT EXISTS sync_cursors (
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    chat_id TEXT NOT NULL,
    last_synced_ts INTEGER NOT NULL,
    PRIMARY KEY (account_id, chat_id)
);

CREATE TABLE IF NOT EXISTS seen_events (
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    event_id TEXT NOT NULL,
    seen_at INTEGER NOT NULL,
    PRIMARY KEY (account_id, event_id)
);

CREATE INDEX IF NOT EXISTS idx_seen_events_seen_at
    ON seen_events(seen_at);

CREATE TABLE IF NOT EXISTS app_settings (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS security_events (
    id TEXT PRIMARY KEY NOT NULL,
    event_type TEXT NOT NULL,
    instance_id TEXT,
    outcome TEXT NOT NULL,
    metadata_redacted TEXT NOT NULL,
    created_at TEXT NOT NULL
);
