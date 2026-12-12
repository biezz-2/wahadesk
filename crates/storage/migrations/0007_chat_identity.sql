-- Migration 0007: chat identity (issue 1+2)
-- Canonical phone (formatted, PN-derived only) and alternate LID JID so
-- legacy LID-keyed chats can merge into their PN form.

ALTER TABLE chats ADD COLUMN phone TEXT;
ALTER TABLE chats ADD COLUMN lid TEXT;
