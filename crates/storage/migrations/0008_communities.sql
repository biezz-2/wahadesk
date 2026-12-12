-- Issue 7: pohon komunitas persisten (parent, pengumuman, subgrup yang
-- diikuti maupun yang belum punya percakapan / belum diikuti) dan relasi
-- grup->komunitas pada baris chat. Channel (@newsletter) tidak punya relasi
-- parent/linked di protokol whatsmeow, jadi tidak ada kolom relasi channel
-- di sini; channel tetap baris chat is_channel yang terpisah.

ALTER TABLE chats ADD COLUMN community_name TEXT;
ALTER TABLE chats ADD COLUMN is_announcement INTEGER NOT NULL DEFAULT 0;

CREATE TABLE IF NOT EXISTS communities (
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    community_jid TEXT NOT NULL,
    name TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    announcement_jid TEXT,
    announcement_name TEXT,
    announcement_joined INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    updated_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account_id, community_jid)
);

CREATE TABLE IF NOT EXISTS community_subgroups (
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    community_jid TEXT NOT NULL,
    subgroup_jid TEXT NOT NULL,
    name TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    participant_count INTEGER NOT NULL DEFAULT 0,
    is_announcement INTEGER NOT NULL DEFAULT 0,
    joined INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account_id, community_jid, subgroup_jid)
);

CREATE INDEX IF NOT EXISTS idx_community_subgroups_account
    ON community_subgroups(account_id, community_jid);
