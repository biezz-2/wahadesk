-- Migration 0006: Calls History (§3.5, F10-06)
-- Forward-only migration storing local call log records per account.

CREATE TABLE IF NOT EXISTS calls (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    call_id TEXT NOT NULL,
    peer_jid TEXT NOT NULL,
    peer_name TEXT NOT NULL DEFAULT '',
    direction TEXT NOT NULL CHECK (direction IN ('incoming', 'outgoing')),
    is_video INTEGER NOT NULL DEFAULT 0,
    is_group INTEGER NOT NULL DEFAULT 0,
    started_at INTEGER NOT NULL,
    duration_s INTEGER NOT NULL DEFAULT 0,
    outcome TEXT NOT NULL CHECK (outcome IN ('completed', 'missed', 'rejected', 'failed', 'busy')),
    UNIQUE (account_id, call_id)
);

CREATE INDEX IF NOT EXISTS idx_calls_account_started
    ON calls (account_id, started_at DESC);
