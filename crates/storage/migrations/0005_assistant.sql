-- Migration 0005: AI Assistant providers, sessions, messages, tool policy, chat scope, audit log, scheduled messages (§3.5, F8-08).
-- Note: API keys are NEVER stored here; `secret_ref` points to an OS Credential Manager / Keyring entry (F8-04).

CREATE TABLE IF NOT EXISTS ai_providers (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL,
    kind            TEXT NOT NULL CHECK (kind IN ('openai', 'anthropic')),
    base_url        TEXT NOT NULL,
    model           TEXT NOT NULL,
    secret_ref      TEXT NOT NULL,
    supports_tools  INTEGER NOT NULL DEFAULT 1,
    consented_at    INTEGER,
    created_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS ai_sessions (
    id              TEXT PRIMARY KEY,
    account_id      TEXT NOT NULL,
    provider_id     TEXT,
    title           TEXT NOT NULL,
    tainted         INTEGER NOT NULL DEFAULT 0,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_ai_sessions_account_updated
    ON ai_sessions (account_id, updated_at DESC);

CREATE TABLE IF NOT EXISTS ai_messages (
    id              TEXT PRIMARY KEY,
    session_id      TEXT NOT NULL REFERENCES ai_sessions(id) ON DELETE CASCADE,
    role            TEXT NOT NULL CHECK (role IN ('system', 'user', 'assistant', 'tool')),
    content         TEXT NOT NULL,
    tool_calls_json TEXT,
    tool_call_id    TEXT,
    created_at      INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_ai_messages_session_created
    ON ai_messages (session_id, created_at ASC);

CREATE TABLE IF NOT EXISTS ai_tool_policy (
    account_id      TEXT NOT NULL,
    tool_name       TEXT NOT NULL,
    mode            TEXT NOT NULL CHECK (mode IN ('off', 'ask', 'auto')),
    updated_at      INTEGER NOT NULL,
    PRIMARY KEY (account_id, tool_name)
);

CREATE TABLE IF NOT EXISTS ai_chat_scope (
    account_id              TEXT PRIMARY KEY,
    scope_kind              TEXT NOT NULL CHECK (scope_kind IN ('active_chat', 'selected_chats', 'all_chats')),
    allowed_chat_ids_json   TEXT NOT NULL DEFAULT '[]',
    excluded_chat_ids_json  TEXT NOT NULL DEFAULT '[]',
    send_allowlist_json     TEXT NOT NULL DEFAULT '[]',
    updated_at              INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS ai_audit (
    id              TEXT PRIMARY KEY,
    account_id      TEXT NOT NULL,
    session_id      TEXT,
    tool_name       TEXT NOT NULL,
    args_summary    TEXT NOT NULL,
    decision        TEXT NOT NULL,
    outcome         TEXT NOT NULL,
    provider_name   TEXT NOT NULL,
    created_at      INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_ai_audit_account_created
    ON ai_audit (account_id, created_at DESC);

CREATE TABLE IF NOT EXISTS scheduled_messages (
    id              TEXT PRIMARY KEY,
    account_id      TEXT NOT NULL,
    chat_id         TEXT NOT NULL,
    body            TEXT NOT NULL,
    send_at         INTEGER NOT NULL,
    status          TEXT NOT NULL CHECK (status IN ('pending', 'sent', 'cancelled', 'failed')),
    created_at      INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_scheduled_messages_due
    ON scheduled_messages (status, send_at ASC);
