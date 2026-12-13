-- Operasi pesan: diteruskan + semat di chat (edit/revoke sudah ada sejak 0001).
ALTER TABLE messages ADD COLUMN is_forwarded INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN forwarding_score INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN pinned_until INTEGER;
CREATE INDEX IF NOT EXISTS idx_messages_pinned ON messages(account_id, chat_id, pinned_until);
