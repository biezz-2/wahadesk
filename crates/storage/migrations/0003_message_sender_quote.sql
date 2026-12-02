ALTER TABLE messages ADD COLUMN sender_jid TEXT;
ALTER TABLE messages ADD COLUMN sender_name TEXT;
ALTER TABLE messages ADD COLUMN sender_phone TEXT;
ALTER TABLE messages ADD COLUMN quoted_id TEXT;
ALTER TABLE messages ADD COLUMN quoted_sender TEXT;
ALTER TABLE messages ADD COLUMN quoted_body TEXT;
ALTER TABLE messages ADD COLUMN reaction TEXT;
