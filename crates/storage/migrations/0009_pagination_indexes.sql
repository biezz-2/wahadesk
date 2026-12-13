-- Paginasi riwayat: indeks urutan daftar chat & cursor pesan lama.
CREATE INDEX IF NOT EXISTS idx_chats_account_pinned_ts
    ON chats(account_id, is_pinned DESC, last_message_ts DESC, name ASC, chat_id ASC);
CREATE INDEX IF NOT EXISTS idx_messages_account_chat_ts_id
    ON messages(account_id, chat_id, timestamp DESC, message_id DESC);
