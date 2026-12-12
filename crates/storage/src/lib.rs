use chrono::{DateTime, Utc};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Row, SqlitePool};
use std::path::Path;
use std::str::FromStr;
use thiserror::Error;
use wahadesk_core::{
    Account, Chat, ConnectionKind, Message, MessageDirection, SecurityEvent, SyncCursor,
    WahaInstance,
};

pub const DEFAULT_RETENTION_DAYS: i64 = 30;
pub const MAX_PAGE_SIZE: i64 = 200;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("Galat database SQLite: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("Galat migrasi skema: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("Nomor WhatsApp ({0}) sudah tertaut ke instance lain (FR-010)")]
    DuplicatePhoneNumber(String),
    #[error("Galat I/O berkas database: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct Storage {
    pool: SqlitePool,
}

impl Storage {
    /// Opens SQLite cache with `create_if_missing`, `foreign_keys`, WAL, `secure_delete`,
    /// and owner-only permissions on Unix (PRD Bagian 10, fixes A7).
    pub async fn open(db_path: &Path) -> Result<Self, StorageError> {
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let opts = SqliteConnectOptions::new()
            .filename(db_path)
            .create_if_missing(true)
            .foreign_keys(true)
            .journal_mode(SqliteJournalMode::Wal)
            .pragma("secure_delete", "ON");

        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(opts)
            .await?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if db_path.exists() {
                let _ = std::fs::set_permissions(db_path, std::fs::Permissions::from_mode(0o600));
            }
        }

        sqlx::migrate!("./migrations").run(&pool).await?;
        Ok(Self { pool })
    }

    /// Opens an in-memory SQLite database for automated testing.
    pub async fn open_in_memory() -> Result<Self, StorageError> {
        let opts = SqliteConnectOptions::from_str("sqlite::memory:")?
            .foreign_keys(true)
            .pragma("secure_delete", "ON");

        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await?;

        sqlx::migrate!("./migrations").run(&pool).await?;
        Ok(Self { pool })
    }

    pub async fn upsert_instance(&self, inst: &WahaInstance) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO waha_instances (id, name, base_url, kind, keyring_entry, custom_ca_pem_path, active, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               base_url = excluded.base_url,
               kind = excluded.kind,
               keyring_entry = excluded.keyring_entry,
               custom_ca_pem_path = excluded.custom_ca_pem_path,
               active = excluded.active",
        )
        .bind(&inst.id)
        .bind(&inst.name)
        .bind(&inst.base_url)
        .bind(inst.kind.as_str())
        .bind(&inst.keyring_entry)
        .bind(&inst.custom_ca_pem_path)
        .bind(if inst.active { 1i64 } else { 0i64 })
        .bind(inst.created_at.to_rfc3339())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_instances(&self) -> Result<Vec<WahaInstance>, StorageError> {
        let rows = sqlx::query(
            "SELECT id, name, base_url, kind, keyring_entry, custom_ca_pem_path, active, created_at
             FROM waha_instances ORDER BY created_at ASC",
        )
        .fetch_all(&self.pool)
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let created_raw: String = row.try_get("created_at")?;
            let created_at = DateTime::parse_from_rfc3339(&created_raw)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            out.push(WahaInstance {
                id: row.try_get("id")?,
                name: row.try_get("name")?,
                base_url: row.try_get("base_url")?,
                kind: ConnectionKind::from_str_lossy(&row.try_get::<String, _>("kind")?),
                keyring_entry: row.try_get("keyring_entry")?,
                custom_ca_pem_path: row.try_get("custom_ca_pem_path")?,
                active: row.try_get::<i64, _>("active")? != 0,
                created_at,
            });
        }
        Ok(out)
    }

    pub async fn delete_instance(&self, instance_id: &str) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM waha_instances WHERE id = ?1")
            .bind(instance_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Upserts an account while enforcing FR-010: the same WhatsApp `me_id` cannot bind to
    /// two different instances simultaneously.
    pub async fn upsert_account(&self, acc: &Account) -> Result<(), StorageError> {
        if let Some(ref me_id) = acc.me_id {
            let existing =
                sqlx::query("SELECT id, instance_id FROM accounts WHERE me_id = ?1 AND id != ?2")
                    .bind(me_id)
                    .bind(&acc.id)
                    .fetch_optional(&self.pool)
                    .await?;

            if existing.is_some() {
                return Err(StorageError::DuplicatePhoneNumber(
                    wahadesk_core::mask_identifier(me_id),
                ));
            }
        }

        sqlx::query(
            "INSERT INTO accounts (id, instance_id, session_name, me_id, display_name, status, engine_name, read_only, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
               me_id = excluded.me_id,
               display_name = excluded.display_name,
               status = excluded.status,
               engine_name = excluded.engine_name,
               read_only = excluded.read_only,
               updated_at = excluded.updated_at",
        )
        .bind(&acc.id)
        .bind(&acc.instance_id)
        .bind(&acc.session_name)
        .bind(&acc.me_id)
        .bind(&acc.display_name)
        .bind(&acc.status)
        .bind(&acc.engine_name)
        .bind(if acc.read_only { 1i64 } else { 0i64 })
        .bind(acc.updated_at.to_rfc3339())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_accounts(&self) -> Result<Vec<Account>, StorageError> {
        let rows = sqlx::query(
            "SELECT id, instance_id, session_name, me_id, display_name, status, engine_name, read_only, updated_at
             FROM accounts ORDER BY updated_at DESC",
        )
        .fetch_all(&self.pool)
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let updated_raw: String = row.try_get("updated_at")?;
            let updated_at = DateTime::parse_from_rfc3339(&updated_raw)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            out.push(Account {
                id: row.try_get("id")?,
                instance_id: row.try_get("instance_id")?,
                session_name: row.try_get("session_name")?,
                me_id: row.try_get("me_id")?,
                display_name: row.try_get("display_name")?,
                status: row.try_get("status")?,
                engine_name: row.try_get("engine_name")?,
                read_only: row.try_get::<i64, _>("read_only")? != 0,
                updated_at,
            });
        }
        Ok(out)
    }

    /// Deletes an account and cascades deletion of all chats, messages, cursors, and seen_events (FR-017).
    pub async fn delete_account_and_data(&self, account_id: &str) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM accounts WHERE id = ?1")
            .bind(account_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn upsert_chat(&self, chat: &Chat) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO chats (account_id, chat_id, name, unread_count, last_message_ts, last_message_preview, picture_ref, is_archived, is_pinned, is_channel)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(account_id, chat_id) DO UPDATE SET
               name = CASE
                 WHEN excluded.name IS NOT NULL AND excluded.name != '' AND excluded.name != excluded.chat_id
                 THEN excluded.name
                 ELSE chats.name
               END,
               unread_count = excluded.unread_count,
               last_message_ts = MAX(COALESCE(chats.last_message_ts, 0), COALESCE(excluded.last_message_ts, 0)),
               last_message_preview = COALESCE(excluded.last_message_preview, chats.last_message_preview),
               picture_ref = COALESCE(excluded.picture_ref, chats.picture_ref),
               is_archived = MAX(chats.is_archived, excluded.is_archived),
               is_pinned = MAX(chats.is_pinned, excluded.is_pinned),
               is_channel = MAX(chats.is_channel, excluded.is_channel)",
        )
        .bind(&chat.account_id)
        .bind(&chat.chat_id)
        .bind(&chat.name)
        .bind(chat.unread_count)
        .bind(chat.last_message_ts)
        .bind(&chat.last_message_preview)
        .bind(&chat.picture_ref)
        .bind(if chat.is_archived { 1i64 } else { 0i64 })
        .bind(if chat.is_pinned { 1i64 } else { 0i64 })
        .bind(if chat.is_channel { 1i64 } else { 0i64 })
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Paginated chats capped at 50 items per page (FR-006).
    pub async fn list_chats(
        &self,
        account_id: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Chat>, StorageError> {
        let capped_limit = limit.clamp(1, MAX_PAGE_SIZE);
        let safe_offset = offset.max(0);

        let rows = sqlx::query(
            "SELECT account_id, chat_id, name, unread_count, last_message_ts, last_message_preview, picture_ref, is_archived, is_pinned, is_channel
             FROM chats
             WHERE account_id = ?1
             ORDER BY is_pinned DESC, COALESCE(last_message_ts, 0) DESC, name ASC
             LIMIT ?2 OFFSET ?3",
        )
        .bind(account_id)
        .bind(capped_limit)
        .bind(safe_offset)
        .fetch_all(&self.pool)
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(Chat {
                account_id: row.try_get("account_id")?,
                chat_id: row.try_get("chat_id")?,
                name: row.try_get("name")?,
                unread_count: row.try_get("unread_count")?,
                last_message_ts: row.try_get("last_message_ts")?,
                last_message_preview: row.try_get("last_message_preview")?,
                picture_ref: row.try_get("picture_ref")?,
                is_archived: row.try_get::<i64, _>("is_archived")? != 0,
                is_pinned: row.try_get::<i64, _>("is_pinned")? != 0,
                is_channel: row.try_get::<i64, _>("is_channel")? != 0,
            });
        }
        Ok(out)
    }

    /// Idempotent message upsert keyed by `(account_id, message_id)` (FR-007, FR-009).
    pub async fn upsert_message(&self, msg: &Message) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await?;
        Self::upsert_message_with_tx(&mut tx, msg).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn upsert_message_with_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        msg: &Message,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO messages (account_id, message_id, chat_id, direction, msg_type, body, media_ref, ack, timestamp, is_edited, is_revoked, sender_jid, sender_name, sender_phone, quoted_id, quoted_sender, quoted_body, reaction)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
             ON CONFLICT(account_id, message_id) DO UPDATE SET
               msg_type = excluded.msg_type,
               body = excluded.body,
               media_ref = COALESCE(excluded.media_ref, messages.media_ref),
               ack = MAX(messages.ack, excluded.ack),
               is_edited = MAX(messages.is_edited, excluded.is_edited),
               is_revoked = MAX(messages.is_revoked, excluded.is_revoked),
               sender_jid = COALESCE(excluded.sender_jid, messages.sender_jid),
               sender_name = COALESCE(excluded.sender_name, messages.sender_name),
               sender_phone = COALESCE(excluded.sender_phone, messages.sender_phone),
               quoted_id = COALESCE(excluded.quoted_id, messages.quoted_id),
               quoted_sender = COALESCE(excluded.quoted_sender, messages.quoted_sender),
               quoted_body = COALESCE(excluded.quoted_body, messages.quoted_body),
               reaction = COALESCE(excluded.reaction, messages.reaction)",
        )
        .bind(&msg.account_id)
        .bind(&msg.message_id)
        .bind(&msg.chat_id)
        .bind(msg.direction.as_str())
        .bind(&msg.msg_type)
        .bind(&msg.body)
        .bind(&msg.media_ref)
        .bind(msg.ack)
        .bind(msg.timestamp)
        .bind(if msg.is_edited { 1i64 } else { 0i64 })
        .bind(if msg.is_revoked { 1i64 } else { 0i64 })
        .bind(&msg.sender_jid)
        .bind(&msg.sender_name)
        .bind(&msg.sender_phone)
        .bind(&msg.quoted_id)
        .bind(&msg.quoted_sender)
        .bind(&msg.quoted_body)
        .bind(&msg.reaction)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    /// Updates chat metadata from an incoming/outgoing message without overwriting
    /// existing contact names with raw JIDs or clobbering `is_pinned` / `is_archived` (B-01).
    async fn upsert_chat_from_message_with_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        msg: &Message,
        contact_name: Option<&str>,
        is_active_chat: bool,
    ) -> Result<(), StorageError> {
        let inbound = msg.direction == MessageDirection::Inbound;
        let unread_delta: i64 = if inbound && !is_active_chat { 1 } else { 0 };
        let active_flag: i64 = if is_active_chat { 1 } else { 0 };
        let candidate_name = contact_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&msg.chat_id);
        let is_channel: i64 = if msg.chat_id.ends_with("@newsletter") {
            1
        } else {
            0
        };

        sqlx::query(
            "INSERT INTO chats (account_id, chat_id, name, unread_count, last_message_ts, last_message_preview, picture_ref, is_archived, is_pinned, is_channel)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, 0, 0, ?7)
             ON CONFLICT(account_id, chat_id) DO UPDATE SET
               name = CASE
                 WHEN excluded.name IS NOT NULL AND excluded.name != '' AND excluded.name != excluded.chat_id
                 THEN excluded.name
                 ELSE chats.name
               END,
               unread_count = CASE
                 WHEN ?8 = 1 THEN 0
                 ELSE chats.unread_count + ?4
               END,
               last_message_ts = MAX(COALESCE(chats.last_message_ts, 0), excluded.last_message_ts),
               last_message_preview = CASE
                 WHEN excluded.last_message_ts >= COALESCE(chats.last_message_ts, 0)
                 THEN excluded.last_message_preview
                 ELSE chats.last_message_preview
               END,
               is_channel = MAX(chats.is_channel, excluded.is_channel)",
        )
        .bind(&msg.account_id)
        .bind(&msg.chat_id)
        .bind(candidate_name)
        .bind(unread_delta)
        .bind(msg.timestamp)
        .bind(&msg.body)
        .bind(is_channel)
        .bind(active_flag)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    async fn upsert_sync_cursor_with_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        cursor: &SyncCursor,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO sync_cursors (account_id, chat_id, last_synced_ts)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(account_id, chat_id) DO UPDATE SET
               last_synced_ts = MAX(sync_cursors.last_synced_ts, excluded.last_synced_ts)",
        )
        .bind(&cursor.account_id)
        .bind(&cursor.chat_id)
        .bind(cursor.last_synced_ts)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    /// Atomically processes an incoming/outbound message event inside a single SQLite
    /// transaction: checks/inserts `seen_events`, upserts message, updates chat metadata
    /// without clobbering pin/archive/name (B-01), and advances `sync_cursors` (B-02).
    /// Returns `Ok(true)` if newly processed, `Ok(false)` if already seen.
    pub async fn process_incoming_message_tx(
        &self,
        account_id: &str,
        event_id: &str,
        seen_at_ts: i64,
        msg: &Message,
        contact_name: Option<&str>,
        is_active_chat: bool,
    ) -> Result<bool, StorageError> {
        let mut tx = self.pool.begin().await?;

        let seen_res = sqlx::query(
            "INSERT OR IGNORE INTO seen_events (account_id, event_id, seen_at) VALUES (?1, ?2, ?3)",
        )
        .bind(account_id)
        .bind(event_id)
        .bind(seen_at_ts)
        .execute(&mut *tx)
        .await?;

        if seen_res.rows_affected() == 0 {
            tx.rollback().await?;
            return Ok(false);
        }

        Self::upsert_message_with_tx(&mut tx, msg).await?;
        Self::upsert_chat_from_message_with_tx(&mut tx, msg, contact_name, is_active_chat).await?;

        if msg.timestamp > 0 {
            Self::upsert_sync_cursor_with_tx(
                &mut tx,
                &SyncCursor {
                    account_id: account_id.to_string(),
                    chat_id: msg.chat_id.clone(),
                    last_synced_ts: msg.timestamp,
                },
            )
            .await?;
        }

        tx.commit().await?;
        Ok(true)
    }

    /// Atomically processes a message edit/revoke event inside a single SQLite transaction (B-02).
    pub async fn process_message_mutation_tx(
        &self,
        account_id: &str,
        event_id: &str,
        seen_at_ts: i64,
        msg: &Message,
    ) -> Result<bool, StorageError> {
        let mut tx = self.pool.begin().await?;

        let seen_res = sqlx::query(
            "INSERT OR IGNORE INTO seen_events (account_id, event_id, seen_at) VALUES (?1, ?2, ?3)",
        )
        .bind(account_id)
        .bind(event_id)
        .bind(seen_at_ts)
        .execute(&mut *tx)
        .await?;

        if seen_res.rows_affected() == 0 {
            tx.rollback().await?;
            return Ok(false);
        }

        Self::upsert_message_with_tx(&mut tx, msg).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Resets unread count to 0 when the user opens a chat.
    pub async fn mark_chat_read(
        &self,
        account_id: &str,
        chat_id: &str,
    ) -> Result<(), StorageError> {
        sqlx::query("UPDATE chats SET unread_count = 0 WHERE account_id = ?1 AND chat_id = ?2")
            .bind(account_id)
            .bind(chat_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Paginated conversation history capped at 50 messages per page (FR-007).
    pub async fn list_messages(
        &self,
        account_id: &str,
        chat_id: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Message>, StorageError> {
        let capped_limit = limit.clamp(1, MAX_PAGE_SIZE);
        let safe_offset = offset.max(0);

        let rows = sqlx::query(
            "SELECT account_id, message_id, chat_id, direction, msg_type, body, media_ref, ack, timestamp, is_edited, is_revoked, sender_jid, sender_name, sender_phone, quoted_id, quoted_sender, quoted_body, reaction
             FROM messages
             WHERE account_id = ?1 AND chat_id = ?2
             ORDER BY timestamp DESC
             LIMIT ?3 OFFSET ?4",
        )
        .bind(account_id)
        .bind(chat_id)
        .bind(capped_limit)
        .bind(safe_offset)
        .fetch_all(&self.pool)
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(Message {
                account_id: row.try_get("account_id")?,
                message_id: row.try_get("message_id")?,
                chat_id: row.try_get("chat_id")?,
                direction: MessageDirection::from_str_lossy(
                    &row.try_get::<String, _>("direction")?,
                ),
                msg_type: row.try_get("msg_type")?,
                body: row.try_get("body")?,
                media_ref: row.try_get("media_ref")?,
                ack: row.try_get("ack")?,
                timestamp: row.try_get("timestamp")?,
                is_edited: row.try_get::<i64, _>("is_edited")? != 0,
                is_revoked: row.try_get::<i64, _>("is_revoked")? != 0,
                sender_jid: row.try_get("sender_jid")?,
                sender_name: row.try_get("sender_name")?,
                sender_phone: row.try_get("sender_phone")?,
                quoted_id: row.try_get("quoted_id")?,
                quoted_sender: row.try_get("quoted_sender")?,
                quoted_body: row.try_get("quoted_body")?,
                reaction: row.try_get("reaction")?,
            });
        }
        out.reverse();
        Ok(out)
    }

    /// Parameterized local search across cached messages for a single account (FR-013, BOLA-safe).
    pub async fn search_messages(
        &self,
        account_id: &str,
        query_text: &str,
        limit: i64,
    ) -> Result<Vec<Message>, StorageError> {
        let pattern = format!("%{}%", query_text.replace('%', "\\%").replace('_', "\\_"));
        let capped_limit = limit.clamp(1, MAX_PAGE_SIZE);

        let rows = sqlx::query(
            "SELECT account_id, message_id, chat_id, direction, msg_type, body, media_ref, ack, timestamp, is_edited, is_revoked, sender_jid, sender_name, sender_phone, quoted_id, quoted_sender, quoted_body, reaction
             FROM messages
             WHERE account_id = ?1 AND body LIKE ?2 ESCAPE '\\'
             ORDER BY timestamp DESC
             LIMIT ?3",
        )
        .bind(account_id)
        .bind(pattern)
        .bind(capped_limit)
        .fetch_all(&self.pool)
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(Message {
                account_id: row.try_get("account_id")?,
                message_id: row.try_get("message_id")?,
                chat_id: row.try_get("chat_id")?,
                direction: MessageDirection::from_str_lossy(
                    &row.try_get::<String, _>("direction")?,
                ),
                msg_type: row.try_get("msg_type")?,
                body: row.try_get("body")?,
                media_ref: row.try_get("media_ref")?,
                ack: row.try_get("ack")?,
                timestamp: row.try_get("timestamp")?,
                is_edited: row.try_get::<i64, _>("is_edited")? != 0,
                is_revoked: row.try_get::<i64, _>("is_revoked")? != 0,
                sender_jid: row.try_get("sender_jid")?,
                sender_name: row.try_get("sender_name")?,
                sender_phone: row.try_get("sender_phone")?,
                quoted_id: row.try_get("quoted_id")?,
                quoted_sender: row.try_get("quoted_sender")?,
                quoted_body: row.try_get("quoted_body")?,
                reaction: row.try_get("reaction")?,
            });
        }
        Ok(out)
    }

    /// Records a WebSocket event ID for idempotent dedupe. Returns `true` if the event is new.
    pub async fn record_seen_event(
        &self,
        account_id: &str,
        event_id: &str,
        seen_at_ts: i64,
    ) -> Result<bool, StorageError> {
        let result = sqlx::query(
            "INSERT OR IGNORE INTO seen_events (account_id, event_id, seen_at) VALUES (?1, ?2, ?3)",
        )
        .bind(account_id)
        .bind(event_id)
        .bind(seen_at_ts)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn upsert_sync_cursor(&self, cursor: &SyncCursor) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO sync_cursors (account_id, chat_id, last_synced_ts)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(account_id, chat_id) DO UPDATE SET
               last_synced_ts = MAX(sync_cursors.last_synced_ts, excluded.last_synced_ts)",
        )
        .bind(&cursor.account_id)
        .bind(&cursor.chat_id)
        .bind(cursor.last_synced_ts)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_sync_cursor(
        &self,
        account_id: &str,
        chat_id: &str,
    ) -> Result<Option<i64>, StorageError> {
        let row = sqlx::query(
            "SELECT last_synced_ts FROM sync_cursors WHERE account_id = ?1 AND chat_id = ?2",
        )
        .bind(account_id)
        .bind(chat_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| r.get::<i64, _>("last_synced_ts")))
    }

    /// Prunes messages and seen_events older than `retention_days` (PRD Bagian 10).
    pub async fn prune_older_than(&self, retention_days: i64) -> Result<u64, StorageError> {
        let cutoff = Utc::now().timestamp() - retention_days.max(1) * 86_400;
        let msg_del = sqlx::query("DELETE FROM messages WHERE timestamp < ?1")
            .bind(cutoff)
            .execute(&self.pool)
            .await?
            .rows_affected();
        let ev_del = sqlx::query("DELETE FROM seen_events WHERE seen_at < ?1")
            .bind(cutoff)
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(msg_del + ev_del)
    }

    pub async fn record_security_event(&self, ev: &SecurityEvent) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO security_events (id, event_type, instance_id, outcome, metadata_redacted, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .bind(&ev.id)
        .bind(&ev.event_type)
        .bind(&ev.instance_id)
        .bind(&ev.outcome)
        .bind(&ev.metadata_redacted)
        .bind(ev.created_at.to_rfc3339())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_security_events(
        &self,
        limit: i64,
    ) -> Result<Vec<SecurityEvent>, StorageError> {
        let rows = sqlx::query(
            "SELECT id, event_type, instance_id, outcome, metadata_redacted, created_at
             FROM security_events ORDER BY created_at DESC LIMIT ?1",
        )
        .bind(limit.clamp(1, 200))
        .fetch_all(&self.pool)
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let created_raw: String = row.try_get("created_at")?;
            let created_at = DateTime::parse_from_rfc3339(&created_raw)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            out.push(SecurityEvent {
                id: row.try_get("id")?,
                event_type: row.try_get("event_type")?,
                instance_id: row.try_get("instance_id")?,
                outcome: row.try_get("outcome")?,
                metadata_redacted: row.try_get("metadata_redacted")?,
                created_at,
            });
        }
        Ok(out)
    }

    pub async fn set_setting(&self, key: &str, value: &str) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_setting(&self, key: &str) -> Result<Option<String>, StorageError> {
        let row = sqlx::query("SELECT value FROM app_settings WHERE key = ?1")
            .bind(key)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| r.get::<String, _>("value")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_instance(id: &str) -> WahaInstance {
        WahaInstance {
            id: id.to_string(),
            name: format!("Instance {id}"),
            base_url: "http://127.0.0.1:3000".to_string(),
            kind: ConnectionKind::Local,
            keyring_entry: format!("wahadesk:{id}"),
            custom_ca_pem_path: None,
            active: true,
            created_at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn duplicate_me_id_across_instances_is_blocked() {
        let storage = Storage::open_in_memory().await.unwrap();
        storage
            .upsert_instance(&sample_instance("inst-1"))
            .await
            .unwrap();
        storage
            .upsert_instance(&sample_instance("inst-2"))
            .await
            .unwrap();

        let acc1 = Account {
            id: "acc-1".into(),
            instance_id: "inst-1".into(),
            session_name: "default".into(),
            me_id: Some("6281234567890@c.us".into()),
            display_name: Some("Pribadi".into()),
            status: "WORKING".into(),
            engine_name: Some("NOWEB".into()),
            read_only: false,
            updated_at: Utc::now(),
        };
        storage.upsert_account(&acc1).await.unwrap();

        let acc2 = Account {
            id: "acc-2".into(),
            instance_id: "inst-2".into(),
            session_name: "default".into(),
            me_id: Some("6281234567890@c.us".into()),
            display_name: Some("Duplikat".into()),
            status: "WORKING".into(),
            engine_name: Some("WEBJS".into()),
            read_only: false,
            updated_at: Utc::now(),
        };
        let err = storage.upsert_account(&acc2).await.unwrap_err();
        assert!(matches!(err, StorageError::DuplicatePhoneNumber(_)));
    }

    #[tokio::test]
    async fn replaying_1000_events_produces_no_duplicate_messages() {
        let storage = Storage::open_in_memory().await.unwrap();
        storage
            .upsert_instance(&sample_instance("inst-1"))
            .await
            .unwrap();
        storage
            .upsert_account(&Account {
                id: "acc-1".into(),
                instance_id: "inst-1".into(),
                session_name: "default".into(),
                me_id: Some("6281111111111@c.us".into()),
                display_name: None,
                status: "WORKING".into(),
                engine_name: Some("GOWS".into()),
                read_only: false,
                updated_at: Utc::now(),
            })
            .await
            .unwrap();

        let msg = Message {
            account_id: "acc-1".into(),
            message_id: "msg-001".into(),
            chat_id: "6282222222222@c.us".into(),
            direction: MessageDirection::Inbound,
            msg_type: "text".into(),
            body: "Halo dunia".into(),
            media_ref: None,
            ack: 1,
            timestamp: Utc::now().timestamp(),
            is_edited: false,
            is_revoked: false,
            sender_jid: None,
            sender_name: None,
            sender_phone: None,
            quoted_id: None,
            quoted_sender: None,
            quoted_body: None,
            reaction: None,
        };

        let mut new_count = 0usize;
        for _ in 0..1000 {
            if storage
                .record_seen_event("acc-1", "evt-001", msg.timestamp)
                .await
                .unwrap()
            {
                new_count += 1;
            }
            storage.upsert_message(&msg).await.unwrap();
        }
        assert_eq!(new_count, 1);

        let msgs = storage
            .list_messages("acc-1", "6282222222222@c.us", 50, 0)
            .await
            .unwrap();
        assert_eq!(msgs.len(), 1);
    }

    #[tokio::test]
    async fn search_blocks_sql_injection_and_wipe_deletes_all() {
        let storage = Storage::open_in_memory().await.unwrap();
        storage
            .upsert_instance(&sample_instance("inst-1"))
            .await
            .unwrap();
        storage
            .upsert_account(&Account {
                id: "acc-1".into(),
                instance_id: "inst-1".into(),
                session_name: "default".into(),
                me_id: None,
                display_name: None,
                status: "WORKING".into(),
                engine_name: None,
                read_only: false,
                updated_at: Utc::now(),
            })
            .await
            .unwrap();

        storage
            .upsert_message(&Message {
                account_id: "acc-1".into(),
                message_id: "m1".into(),
                chat_id: "c1".into(),
                direction: MessageDirection::Inbound,
                msg_type: "text".into(),
                body: "Kontrak proyek WahaDesk".into(),
                media_ref: None,
                ack: 2,
                timestamp: Utc::now().timestamp(),
                is_edited: false,
                is_revoked: false,
                sender_jid: None,
                sender_name: None,
                sender_phone: None,
                quoted_id: None,
                quoted_sender: None,
                quoted_body: None,
                reaction: None,
            })
            .await
            .unwrap();

        // SQLi payload must not drop tables or return unauthorized rows
        let sqli = storage
            .search_messages("acc-1", "' OR 1=1; DROP TABLE messages; --", 50)
            .await
            .unwrap();
        assert!(sqli.is_empty());

        let normal = storage
            .search_messages("acc-1", "WahaDesk", 50)
            .await
            .unwrap();
        assert_eq!(normal.len(), 1);

        // FR-017 wipe
        storage.delete_account_and_data("acc-1").await.unwrap();
        let after_wipe = storage.list_messages("acc-1", "c1", 50, 0).await.unwrap();
        assert!(after_wipe.is_empty());
    }

    #[tokio::test]
    async fn incoming_message_preserves_chat_name_pin_archive_and_increments_unread() {
        let storage = Storage::open_in_memory().await.unwrap();
        storage
            .upsert_instance(&sample_instance("inst-1"))
            .await
            .unwrap();
        storage
            .upsert_account(&Account {
                id: "acc-1".into(),
                instance_id: "inst-1".into(),
                session_name: "default".into(),
                me_id: Some("6281111111111@c.us".into()),
                display_name: None,
                status: "WORKING".into(),
                engine_name: Some("GOWS".into()),
                read_only: false,
                updated_at: Utc::now(),
            })
            .await
            .unwrap();

        storage
            .upsert_chat(&Chat {
                account_id: "acc-1".into(),
                chat_id: "6289999999999@s.whatsapp.net".into(),
                name: "Joko Contoh".into(),
                unread_count: 2,
                last_message_ts: Some(100),
                last_message_preview: Some("Pesan lama".into()),
                picture_ref: None,
                is_archived: true,
                is_pinned: true,
                is_channel: false,
            })
            .await
            .unwrap();

        let inbound = Message {
            account_id: "acc-1".into(),
            message_id: "m-new".into(),
            chat_id: "6289999999999@s.whatsapp.net".into(),
            direction: MessageDirection::Inbound,
            msg_type: "text".into(),
            body: "Halo baru".into(),
            media_ref: None,
            ack: 1,
            timestamp: 200,
            is_edited: false,
            is_revoked: false,
            sender_jid: None,
            sender_name: None,
            sender_phone: None,
            quoted_id: None,
            quoted_sender: None,
            quoted_body: None,
            reaction: None,
        };

        let processed = storage
            .process_incoming_message_tx("acc-1", "evt-b01", 200, &inbound, None, false)
            .await
            .unwrap();
        assert!(processed);

        let chats = storage.list_chats("acc-1", 50, 0).await.unwrap();
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0].name, "Joko Contoh");
        assert!(chats[0].is_pinned);
        assert!(chats[0].is_archived);
        assert_eq!(chats[0].unread_count, 3);
        assert_eq!(chats[0].last_message_ts, Some(200));
        assert_eq!(chats[0].last_message_preview.as_deref(), Some("Halo baru"));
    }

    #[tokio::test]
    async fn failed_transaction_does_not_mark_event_seen_allowing_retry() {
        let storage = Storage::open_in_memory().await.unwrap();
        let msg = Message {
            account_id: "missing-acc".into(),
            message_id: "m-retry".into(),
            chat_id: "6283333333333@s.whatsapp.net".into(),
            direction: MessageDirection::Inbound,
            msg_type: "text".into(),
            body: "Uji rollback".into(),
            media_ref: None,
            ack: 1,
            timestamp: 300,
            is_edited: false,
            is_revoked: false,
            sender_jid: None,
            sender_name: None,
            sender_phone: None,
            quoted_id: None,
            quoted_sender: None,
            quoted_body: None,
            reaction: None,
        };

        // Fails due to missing account FK -> transaction rolls back
        let res = storage
            .process_incoming_message_tx("missing-acc", "evt-retry-1", 300, &msg, None, false)
            .await;
        assert!(res.is_err());

        // Now create the account and replay the exact same event_id -> must succeed as new!
        storage
            .upsert_instance(&sample_instance("inst-1"))
            .await
            .unwrap();
        storage
            .upsert_account(&Account {
                id: "missing-acc".into(),
                instance_id: "inst-1".into(),
                session_name: "default".into(),
                me_id: None,
                display_name: None,
                status: "WORKING".into(),
                engine_name: None,
                read_only: false,
                updated_at: Utc::now(),
            })
            .await
            .unwrap();

        let replayed = storage
            .process_incoming_message_tx("missing-acc", "evt-retry-1", 300, &msg, None, false)
            .await
            .unwrap();
        assert!(replayed);
    }
}
