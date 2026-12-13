-- Daftar kontak terblokir (cache lokal dari GetBlocklist whatsmeow).
-- Sumber kebenaran tetap WhatsApp; tabel ini agar UI info kontak dan
-- daftar terblokir tampil seketika dan konsisten antar-restart.
CREATE TABLE IF NOT EXISTS blocked_contacts (
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    contact_jid TEXT NOT NULL,
    name TEXT NOT NULL DEFAULT '',
    phone TEXT NOT NULL DEFAULT '',
    updated_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account_id, contact_jid)
);
