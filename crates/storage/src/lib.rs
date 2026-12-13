use chrono::{DateTime, Utc};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Row, SqlitePool};
use std::collections::HashMap;
use std::path::Path;
use std::str::FromStr;
use thiserror::Error;
use uuid::Uuid;
use wahadesk_core::{
    better_display_name, display_label_for_jid, is_lid_jid, is_placeholder_name, jid_user,
    Account, Chat, ChatLabel, CommunitySummary, ConnectionKind, GroupMetadata, MediaHubItem,
    MediaHubSort, MediaHubTabKind, Message, MessageDirection, SecurityEvent, SyncCursor,
    WahaInstance,
};

mod message_ops;

pub const DEFAULT_RETENTION_DAYS: i64 = 30;
pub const MAX_PAGE_SIZE: i64 = 200;

/// Filter halaman daftar chat (issue 3). Halaman Arsip/Channel memuat
/// subset-nya sendiri dari engine + storage, bukan memfilter jendela
/// 200 chat teratas yang bisa menyembunyikan arsip/channel lama.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatListFilter {
    All,
    Archived,
    Channels,
}

impl ChatListFilter {
    /// Nilai parameter `filter` overview engine.
    pub fn as_engine_param(self) -> &'static str {
        match self {
            ChatListFilter::All => "all",
            ChatListFilter::Archived => "archived",
            ChatListFilter::Channels => "channel",
        }
    }
}

/// F2-02: 7 default local labels matching Screen 13 (`13_filter_daftar_label.png`).
pub const DEFAULT_SEED_LABELS: &[(&str, &str)] = &[
    ("Pesanan baru", "#53A6FD"),
    ("Menunggu pembayaran", "#FFD279"),
    ("Lunas", "#21C063"),
    ("Pesanan selesai", "#00A884"),
    ("Penting", "#FC9775"),
    ("Tindak lanjut", "#A791FF"),
    ("Prospek", "#53BDEB"),
];

const LATEST_MIGRATION_VERSION: i64 = 11;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallRecord {
    pub id: String,
    pub account_id: String,
    pub call_id: String,
    pub peer_jid: String,
    pub peer_name: String,
    pub direction: String,
    pub is_video: bool,
    pub is_group: bool,
    pub started_at: i64,
    pub duration_s: i64,
    pub outcome: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiProviderRecord {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub base_url: String,
    pub model: String,
    pub secret_ref: String,
    pub supports_tools: bool,
    pub consented_at: Option<i64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiAuditRecord {
    pub id: String,
    pub account_id: String,
    pub session_id: Option<String>,
    pub tool_name: String,
    pub args_summary: String,
    pub decision: String,
    pub outcome: String,
    pub provider_name: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledMessageRecord {
    pub id: String,
    pub account_id: String,
    pub chat_id: String,
    pub body: String,
    pub send_at: i64,
    pub status: String,
    pub created_at: i64,
}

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
    /// automatic pre-migration backup (§3.5), and owner-only permissions on Unix.
    pub async fn open(db_path: &Path) -> Result<Self, StorageError> {
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let existed_before = db_path.exists()
            && std::fs::metadata(db_path)
                .map(|m| m.len() > 0)
                .unwrap_or(false);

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

        // §3.5: Automatic pre-migration backup when upgrading an existing database.
        if existed_before {
            let current_ver: i64 = sqlx::query_scalar(
                "SELECT COALESCE(MAX(version), 0) FROM _sqlx_migrations WHERE success = 1",
            )
            .fetch_one(&pool)
            .await
            .unwrap_or(0);
            if current_ver < LATEST_MIGRATION_VERSION {
                // Flush WAL frames before copying the file so backup is self-consistent.
                let _ = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
                    .execute(&pool)
                    .await;
                let stamp = Utc::now().format("%Y%m%d_%H%M%S");
                let backup_name = format!(
                    "{}.pre_v{}_{}.bak",
                    db_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("cache.db"),
                    LATEST_MIGRATION_VERSION,
                    stamp
                );
                let backup_path = db_path.with_file_name(backup_name);
                let _ = std::fs::copy(db_path, backup_path);
            }
        }

        sqlx::migrate!("./migrations").run(&pool).await?;
        Ok(Self { pool })
    }

    /// F11-03: Opens SQLite with an optional SQLCipher-ready hex key hook (never logged).
    /// When a SQLCipher-enabled `libsqlite3-sys` driver is linked, validates the 64-hex key
    /// and applies `PRAGMA key`. On standard bundled SQLite (see `docs/SECURITY_STORAGE.md`),
    /// validates the key format and opens cleanly with `secure_delete = ON` + OS protections.
    pub async fn open_with_key_hook(
        db_path: &Path,
        key_hex: Option<&str>,
    ) -> Result<Self, StorageError> {
        if let Some(raw) = key_hex {
            let trimmed = raw.trim();
            if trimmed.len() != 64 || !trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(StorageError::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Kunci enkripsi lokal harus 64 karakter heksadesimal (256-bit).",
                )));
            }
        }
        let storage = Self::open(db_path).await?;
        if let Some(raw) = key_hex {
            // Check whether compiled SQLite driver supports SQLCipher (`PRAGMA cipher_version`).
            let cipher_ver: Option<String> = sqlx::query_scalar("PRAGMA cipher_version")
                .fetch_optional(&storage.pool)
                .await
                .unwrap_or(None);
            if cipher_ver.is_some() {
                let pragma = format!("PRAGMA key = \"x'{}'\"", raw.trim());
                let _ = sqlx::query(&pragma).execute(&storage.pool).await;
            }
        }
        Ok(storage)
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

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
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

    /// Upserts an account while enforcing FR-010 and seeding default local labels (F2-02).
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

        self.seed_default_labels(&acc.id).await?;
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

    /// Deletes an account and cascades deletion of all chats, messages, cursors, labels, and seen_events (FR-017).
    pub async fn delete_account_and_data(&self, account_id: &str) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM accounts WHERE id = ?1")
            .bind(account_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    fn row_to_chat(row: &sqlx::sqlite::SqliteRow) -> Result<Chat, StorageError> {
        Ok(Chat {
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
            is_favorite: row.try_get::<i64, _>("is_favorite")? != 0,
            muted_until: row.try_get("muted_until")?,
            is_locked: row.try_get::<i64, _>("is_locked")? != 0,
            community_jid: row.try_get("community_jid")?,
            community_name: row.try_get("community_name")?,
            is_announcement: row.try_get::<i64, _>("is_announcement")? != 0,
            description: row.try_get("description")?,
            participant_count: row.try_get("participant_count")?,
            phone: row.try_get("phone").unwrap_or(None),
            lid: row.try_get("lid").unwrap_or(None),
            // Kolom turunan opsional (subquery pesan terakhir); query lama
            // tanpa kolom ini menghasilkan None, bukan galat.
            last_message_from_me: row
                .try_get::<Option<i64>, _>("last_from_me")
                .ok()
                .flatten()
                .map(|v| v != 0),
            last_message_ack: row.try_get::<Option<i64>, _>("last_ack").ok().flatten(),
        })
    }

    fn row_to_message(row: &sqlx::sqlite::SqliteRow) -> Result<Message, StorageError> {
        Ok(Message {
            account_id: row.try_get("account_id")?,
            message_id: row.try_get("message_id")?,
            chat_id: row.try_get("chat_id")?,
            direction: MessageDirection::from_str_lossy(&row.try_get::<String, _>("direction")?),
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
            is_starred: row.try_get::<i64, _>("is_starred")? != 0,
            file_name: row.try_get("file_name")?,
            file_size: row.try_get("file_size")?,
            mime_type: row.try_get("mime_type")?,
            duration_s: row.try_get("duration_s")?,
            is_view_once: row.try_get::<i64, _>("is_view_once")? != 0,
            expires_at: row.try_get("expires_at")?,
            // Kolom 0009; query lama tanpa kolom ini -> default, bukan galat.
            is_forwarded: row.try_get::<i64, _>("is_forwarded").map(|v| v != 0).unwrap_or(false),
            forwarding_score: row.try_get::<i64, _>("forwarding_score").unwrap_or(0),
            pinned_until: row.try_get::<Option<i64>, _>("pinned_until").ok().flatten(),
        })
    }

    /// Upsert chat dari overview engine. Bendera tersinkron
    /// (arsip/pin/channel/mute) otoritatif dari engine sehingga bisa
    /// turun (unarchive/unpin/unmute dari HP tercermin); bendera lokal
    /// murni (favorit/kunci) dipertahankan dengan MAX karena engine
    /// tidak mengenalnya (issue 3).
    pub async fn upsert_chat(&self, chat: &Chat) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await?;
        // Merge legacy LID-keyed copy into canonical PN chat (issue 1).
        if let Some(lid) = chat.lid.as_deref() {
            if lid != chat.chat_id && is_lid_jid(lid) {
                Self::merge_lid_chat_tx(&mut tx, &chat.account_id, lid, &chat.chat_id).await?;
            }
        }
        // Placeholder names never overwrite a real stored name; a real
        // incoming name always heals a placeholder.
        let existing_name: Option<String> =
            sqlx::query_scalar("SELECT name FROM chats WHERE account_id = ?1 AND chat_id = ?2")
                .bind(&chat.account_id)
                .bind(&chat.chat_id)
                .fetch_optional(&mut *tx)
                .await?;
        let final_name = match existing_name.as_deref() {
            Some(existing) => better_display_name(existing, &chat.name, &chat.chat_id),
            None => {
                if is_placeholder_name(&chat.name, &chat.chat_id) {
                    chat.phone
                        .clone()
                        .unwrap_or_else(|| display_label_for_jid(&chat.chat_id))
                } else {
                    chat.name.trim().to_string()
                }
            }
        };
        sqlx::query(
            "INSERT INTO chats (account_id, chat_id, name, unread_count, last_message_ts, last_message_preview, picture_ref, is_archived, is_pinned, is_channel, is_favorite, muted_until, is_locked, community_jid, description, participant_count, phone, lid, community_name, is_announcement)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)
             ON CONFLICT(account_id, chat_id) DO UPDATE SET
               name = excluded.name,
               unread_count = excluded.unread_count,
               last_message_ts = MAX(COALESCE(chats.last_message_ts, 0), COALESCE(excluded.last_message_ts, 0)),
               last_message_preview = COALESCE(excluded.last_message_preview, chats.last_message_preview),
               picture_ref = COALESCE(excluded.picture_ref, chats.picture_ref),
               is_archived = excluded.is_archived,
               is_pinned = excluded.is_pinned,
               is_channel = excluded.is_channel,
               is_favorite = MAX(chats.is_favorite, excluded.is_favorite),
               muted_until = excluded.muted_until,
               is_locked = MAX(chats.is_locked, excluded.is_locked),
               community_jid = COALESCE(excluded.community_jid, chats.community_jid),
               community_name = COALESCE(excluded.community_name, chats.community_name),
               is_announcement = MAX(chats.is_announcement, excluded.is_announcement),
               description = COALESCE(excluded.description, chats.description),
               participant_count = CASE
                 WHEN excluded.participant_count > 0 THEN excluded.participant_count
                 ELSE chats.participant_count
               END,
               phone = COALESCE(excluded.phone, chats.phone),
               lid = COALESCE(excluded.lid, chats.lid)",
        )
        .bind(&chat.account_id)
        .bind(&chat.chat_id)
        .bind(&final_name)
        .bind(chat.unread_count)
        .bind(chat.last_message_ts)
        .bind(&chat.last_message_preview)
        .bind(&chat.picture_ref)
        .bind(if chat.is_archived { 1i64 } else { 0i64 })
        .bind(if chat.is_pinned { 1i64 } else { 0i64 })
        .bind(if chat.is_channel { 1i64 } else { 0i64 })
        .bind(if chat.is_favorite { 1i64 } else { 0i64 })
        .bind(chat.muted_until)
        .bind(if chat.is_locked { 1i64 } else { 0i64 })
        .bind(&chat.community_jid)
        .bind(&chat.description)
        .bind(chat.participant_count)
        .bind(&chat.phone)
        .bind(&chat.lid)
        .bind(&chat.community_name)
        .bind(if chat.is_announcement { 1i64 } else { 0i64 })
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Move messages/metadata from a legacy LID chat row into the
    /// canonical PN chat row, then remove the LID row.
    async fn merge_lid_chat_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        account_id: &str,
        lid: &str,
        pn: &str,
    ) -> Result<(), StorageError> {
        let lid_row: Option<(String, i64, Option<i64>, Option<String>)> = sqlx::query_as(
            "SELECT name, unread_count, last_message_ts, last_message_preview
             FROM chats WHERE account_id = ?1 AND chat_id = ?2",
        )
        .bind(account_id)
        .bind(lid)
        .fetch_optional(&mut **tx)
        .await?;
        let Some((lid_name, lid_unread, lid_ts, lid_preview)) = lid_row else {
            sqlx::query("UPDATE messages SET chat_id = ?3 WHERE account_id = ?1 AND chat_id = ?2")
                .bind(account_id)
                .bind(lid)
                .bind(pn)
                .execute(&mut **tx)
                .await?;
            sqlx::query(
                "UPDATE messages SET sender_jid = ?3 WHERE account_id = ?1 AND sender_jid = ?2",
            )
            .bind(account_id)
            .bind(lid)
            .bind(pn)
            .execute(&mut **tx)
            .await?;
            return Ok(());
        };
        let pn_exists: bool = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM chats WHERE account_id = ?1 AND chat_id = ?2",
        )
        .bind(account_id)
        .bind(pn)
        .fetch_one(&mut **tx)
        .await?
            > 0;
        if pn_exists {
            let (pn_name, pn_unread, pn_ts, pn_preview): (
                String,
                i64,
                Option<i64>,
                Option<String>,
            ) = sqlx::query_as(
                "SELECT name, unread_count, last_message_ts, last_message_preview
                 FROM chats WHERE account_id = ?1 AND chat_id = ?2",
            )
            .bind(account_id)
            .bind(pn)
            .fetch_one(&mut **tx)
            .await?;
            let merged_name = better_display_name(&lid_name, &pn_name, pn);
            let (merged_ts, merged_preview) = if lid_ts.unwrap_or(0) > pn_ts.unwrap_or(0) {
                (lid_ts, lid_preview)
            } else {
                (pn_ts, pn_preview)
            };
            sqlx::query(
                "UPDATE chats SET
                   name = ?3,
                   unread_count = MAX(unread_count, ?4),
                   last_message_ts = ?5,
                   last_message_preview = COALESCE(?6, last_message_preview),
                   is_archived = MAX(is_archived, (SELECT is_archived FROM chats WHERE account_id = ?1 AND chat_id = ?7)),
                   is_pinned = MAX(is_pinned, (SELECT is_pinned FROM chats WHERE account_id = ?1 AND chat_id = ?7)),
                   is_favorite = MAX(is_favorite, (SELECT is_favorite FROM chats WHERE account_id = ?1 AND chat_id = ?7)),
                   lid = ?7
                 WHERE account_id = ?1 AND chat_id = ?2",
            )
            .bind(account_id)
            .bind(pn)
            .bind(&merged_name)
            .bind(lid_unread.max(pn_unread))
            .bind(merged_ts)
            .bind(&merged_preview)
            .bind(lid)
            .execute(&mut **tx)
            .await?;
        } else {
            sqlx::query("UPDATE chats SET chat_id = ?3, lid = ?2 WHERE account_id = ?1 AND chat_id = ?2")
                .bind(account_id)
                .bind(lid)
                .bind(pn)
                .execute(&mut **tx)
                .await?;
        }
        sqlx::query("UPDATE messages SET chat_id = ?3 WHERE account_id = ?1 AND chat_id = ?2")
            .bind(account_id)
            .bind(lid)
            .bind(pn)
            .execute(&mut **tx)
            .await?;
        sqlx::query("UPDATE messages SET sender_jid = ?3 WHERE account_id = ?1 AND sender_jid = ?2")
            .bind(account_id)
            .bind(lid)
            .bind(pn)
            .execute(&mut **tx)
            .await?;
        // Move local label assignments + sync cursor to the PN chat.
        sqlx::query(
            "INSERT OR IGNORE INTO chat_labels (account_id, chat_id, label_id, assigned_at)
             SELECT account_id, ?3, label_id, assigned_at FROM chat_labels
             WHERE account_id = ?1 AND chat_id = ?2",
        )
        .bind(account_id)
        .bind(lid)
        .bind(pn)
        .execute(&mut **tx)
        .await?;
        sqlx::query("DELETE FROM chat_labels WHERE account_id = ?1 AND chat_id = ?2")
            .bind(account_id)
            .bind(lid)
            .execute(&mut **tx)
            .await?;
        sqlx::query(
            "INSERT INTO sync_cursors (account_id, chat_id, last_synced_ts)
             SELECT account_id, ?3, last_synced_ts FROM sync_cursors
             WHERE account_id = ?1 AND chat_id = ?2
             ON CONFLICT(account_id, chat_id) DO UPDATE SET
               last_synced_ts = MAX(sync_cursors.last_synced_ts, excluded.last_synced_ts)",
        )
        .bind(account_id)
        .bind(lid)
        .bind(pn)
        .execute(&mut **tx)
        .await?;
        sqlx::query("DELETE FROM sync_cursors WHERE account_id = ?1 AND chat_id = ?2")
            .bind(account_id)
            .bind(lid)
            .execute(&mut **tx)
            .await?;
        if pn_exists {
            sqlx::query("DELETE FROM chats WHERE account_id = ?1 AND chat_id = ?2")
                .bind(account_id)
                .bind(lid)
                .execute(&mut **tx)
                .await?;
        }
        Ok(())
    }

    pub async fn get_chat(
        &self,
        account_id: &str,
        chat_id: &str,
    ) -> Result<Option<Chat>, StorageError> {
        let row = sqlx::query(
            "SELECT account_id, chat_id, name, unread_count, last_message_ts, last_message_preview, picture_ref, is_archived, is_pinned, is_channel, is_favorite, muted_until, is_locked, community_jid, description, participant_count, phone, lid, community_name, is_announcement, (SELECT CASE WHEN m.direction = 'outbound' THEN 1 ELSE 0 END FROM messages m WHERE m.account_id = chats.account_id AND m.chat_id = chats.chat_id ORDER BY m.timestamp DESC, m.rowid DESC LIMIT 1) AS last_from_me, (SELECT m.ack FROM messages m WHERE m.account_id = chats.account_id AND m.chat_id = chats.chat_id ORDER BY m.timestamp DESC, m.rowid DESC LIMIT 1) AS last_ack
             FROM chats WHERE account_id = ?1 AND chat_id = ?2",
        )
        .bind(account_id)
        .bind(chat_id)
        .fetch_optional(&self.pool)
        .await?;
        match row {
            Some(r) => Ok(Some(Self::row_to_chat(&r)?)),
            None => Ok(None),
        }
    }

    /// Paginated chats capped at `MAX_PAGE_SIZE` items per page (FR-006).
    pub async fn list_chats(
        &self,
        account_id: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Chat>, StorageError> {
        self.list_chats_filtered(account_id, ChatListFilter::All, limit, offset)
            .await
    }

    /// Daftar chat per halaman (Arsip/Channel) dengan predikat bendera
    /// di SQL, bukan filter di memori atas jendela 200 teratas
    /// (issue 3). Urutan stabil (chat_id sebagai tiebreak) agar
    /// paginasi offset tidak melewatkan/menggandakan baris.
    pub async fn list_chats_filtered(
        &self,
        account_id: &str,
        filter: ChatListFilter,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Chat>, StorageError> {
        let capped_limit = limit.clamp(1, MAX_PAGE_SIZE);
        let safe_offset = offset.max(0);
        let predicate = match filter {
            ChatListFilter::All => "",
            ChatListFilter::Archived => " AND is_archived = 1",
            ChatListFilter::Channels => " AND is_channel = 1 AND is_archived = 0",
        };
        let sql = format!(
            "SELECT account_id, chat_id, name, unread_count, last_message_ts, last_message_preview, picture_ref, is_archived, is_pinned, is_channel, is_favorite, muted_until, is_locked, community_jid, description, participant_count, phone, lid, community_name, is_announcement, (SELECT CASE WHEN m.direction = 'outbound' THEN 1 ELSE 0 END FROM messages m WHERE m.account_id = chats.account_id AND m.chat_id = chats.chat_id ORDER BY m.timestamp DESC, m.rowid DESC LIMIT 1) AS last_from_me, (SELECT m.ack FROM messages m WHERE m.account_id = chats.account_id AND m.chat_id = chats.chat_id ORDER BY m.timestamp DESC, m.rowid DESC LIMIT 1) AS last_ack
             FROM chats
             WHERE account_id = ?1 AND chat_id != 'status@broadcast'{predicate}
             ORDER BY is_pinned DESC, COALESCE(last_message_ts, 0) DESC, name ASC, chat_id ASC
             LIMIT ?2 OFFSET ?3"
        );
        let rows = sqlx::query(&sql)
            .bind(account_id)
            .bind(capped_limit)
            .bind(safe_offset)
            .fetch_all(&self.pool)
            .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(Self::row_to_chat(&row)?);
        }
        Ok(out)
    }

    /// Total chat tersimpan lokal (untuk label "X dari Y" paginasi).
    pub async fn count_chats(&self, account_id: &str) -> Result<i64, StorageError> {
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM chats WHERE account_id = ?1 AND chat_id != 'status@broadcast'",
        )
        .bind(account_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(total)
    }

    /// Total pesan tersimpan lokal untuk satu chat.
    pub async fn count_messages(
        &self,
        account_id: &str,
        chat_id: &str,
    ) -> Result<i64, StorageError> {
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM messages WHERE account_id = ?1 AND chat_id = ?2 AND is_view_once = 0",
        )
        .bind(account_id)
        .bind(chat_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(total)
    }

    // -------------------------------------------------------------------------
    // F2-04: Persistent chat flags & metadata mutators
    // -------------------------------------------------------------------------

    pub async fn set_chat_favorite(
        &self,
        account_id: &str,
        chat_id: &str,
        is_favorite: bool,
    ) -> Result<(), StorageError> {
        sqlx::query("UPDATE chats SET is_favorite = ?3 WHERE account_id = ?1 AND chat_id = ?2")
            .bind(account_id)
            .bind(chat_id)
            .bind(if is_favorite { 1i64 } else { 0i64 })
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_chat_muted(
        &self,
        account_id: &str,
        chat_id: &str,
        muted_until: Option<i64>,
    ) -> Result<(), StorageError> {
        sqlx::query("UPDATE chats SET muted_until = ?3 WHERE account_id = ?1 AND chat_id = ?2")
            .bind(account_id)
            .bind(chat_id)
            .bind(muted_until)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_chat_archived(
        &self,
        account_id: &str,
        chat_id: &str,
        is_archived: bool,
    ) -> Result<(), StorageError> {
        sqlx::query("UPDATE chats SET is_archived = ?3 WHERE account_id = ?1 AND chat_id = ?2")
            .bind(account_id)
            .bind(chat_id)
            .bind(if is_archived { 1i64 } else { 0i64 })
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_chat_pinned(
        &self,
        account_id: &str,
        chat_id: &str,
        is_pinned: bool,
    ) -> Result<(), StorageError> {
        sqlx::query("UPDATE chats SET is_pinned = ?3 WHERE account_id = ?1 AND chat_id = ?2")
            .bind(account_id)
            .bind(chat_id)
            .bind(if is_pinned { 1i64 } else { 0i64 })
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_chat_channel(
        &self,
        account_id: &str,
        chat_id: &str,
        is_channel: bool,
    ) -> Result<(), StorageError> {
        sqlx::query("UPDATE chats SET is_channel = ?3 WHERE account_id = ?1 AND chat_id = ?2")
            .bind(account_id)
            .bind(chat_id)
            .bind(if is_channel { 1i64 } else { 0i64 })
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_chat_locked(
        &self,
        account_id: &str,
        chat_id: &str,
        is_locked: bool,
    ) -> Result<(), StorageError> {
        sqlx::query("UPDATE chats SET is_locked = ?3 WHERE account_id = ?1 AND chat_id = ?2")
            .bind(account_id)
            .bind(chat_id)
            .bind(if is_locked { 1i64 } else { 0i64 })
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn update_chat_group_metadata(
        &self,
        account_id: &str,
        chat_id: &str,
        description: Option<&str>,
        community_jid: Option<&str>,
        participant_count: i64,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "UPDATE chats
             SET description = COALESCE(?3, description),
                 community_jid = COALESCE(?4, community_jid),
                 participant_count = CASE WHEN ?5 > 0 THEN ?5 ELSE participant_count END
             WHERE account_id = ?1 AND chat_id = ?2",
        )
        .bind(account_id)
        .bind(chat_id)
        .bind(description)
        .bind(community_jid)
        .bind(participant_count)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Menyimpan pohon komunitas secara transaksional dan mengaliri relasi
    /// ke baris chats (subgrup yang diikuti + pengumuman, termasuk yang
    /// belum punya percakapan). Subgrup joinable hanya hidup di tabel pohon,
    /// bukan sebagai chat. Relasi basi dibersihkan karena pohon hasil fetch
    /// adalah otoritatif.
    pub async fn replace_communities(
        &self,
        account_id: &str,
        communities: &[CommunitySummary],
    ) -> Result<(), StorageError> {
        let now = Utc::now().timestamp();
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM community_subgroups WHERE account_id = ?1")
            .bind(account_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM communities WHERE account_id = ?1")
            .bind(account_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE chats SET community_jid = NULL, community_name = NULL, is_announcement = 0
             WHERE account_id = ?1 AND community_jid IS NOT NULL",
        )
        .bind(account_id)
        .execute(&mut *tx)
        .await?;
        for comm in communities {
            sqlx::query(
                "INSERT INTO communities (account_id, community_jid, name, description, announcement_jid, announcement_name, announcement_joined, last_error, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )
            .bind(account_id)
            .bind(&comm.jid)
            .bind(&comm.name)
            .bind(&comm.description)
            .bind(&comm.announcement_jid)
            .bind(&comm.announcement_name)
            .bind(if comm.announcement_joined { 1i64 } else { 0i64 })
            .bind(&comm.error)
            .bind(now)
            .execute(&mut *tx)
            .await?;
            // (chat_id, name, description, participant_count, is_announcement, joined)
            let mut subs: Vec<(&str, &str, &str, i64, bool, bool)> = Vec::new();
            if let Some(ann) = comm.announcement_jid.as_deref() {
                subs.push((
                    ann,
                    comm.announcement_name.as_deref().unwrap_or(""),
                    "",
                    0,
                    true,
                    comm.announcement_joined,
                ));
            }
            for d in &comm.joined_subgroup_details {
                subs.push((
                    &d.chat_id,
                    &d.name,
                    &d.description,
                    d.participant_count as i64,
                    false,
                    true,
                ));
            }
            // Kompatibilitas: engine lama hanya mengirim joined_subgroups (JID).
            if comm.joined_subgroup_details.is_empty() {
                for jid in &comm.joined_subgroups {
                    subs.push((jid, "", "", 0, false, true));
                }
            }
            for j in &comm.joinable_subgroups {
                subs.push((
                    &j.chat_id,
                    &j.name,
                    &j.description,
                    j.participant_count as i64,
                    false,
                    false,
                ));
            }
            for (chat_id, name, desc, pcount, is_ann, joined) in subs {
                if chat_id.is_empty() || chat_id == comm.jid {
                    continue;
                }
                sqlx::query(
                    "INSERT INTO community_subgroups (account_id, community_jid, subgroup_jid, name, description, participant_count, is_announcement, joined)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT(account_id, community_jid, subgroup_jid) DO UPDATE SET
                       name = excluded.name, description = excluded.description,
                       participant_count = excluded.participant_count,
                       is_announcement = excluded.is_announcement, joined = excluded.joined",
                )
                .bind(account_id)
                .bind(&comm.jid)
                .bind(chat_id)
                .bind(name)
                .bind(desc)
                .bind(pcount)
                .bind(if is_ann { 1i64 } else { 0i64 })
                .bind(if joined { 1i64 } else { 0i64 })
                .execute(&mut *tx)
                .await?;
                if joined {
                    let display = if name.trim().is_empty() {
                        chat_id
                    } else {
                        name
                    };
                    sqlx::query(
                        "INSERT INTO chats (account_id, chat_id, name, unread_count, community_jid, community_name, is_announcement)
                         VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6)
                         ON CONFLICT(account_id, chat_id) DO UPDATE SET
                           name = CASE WHEN excluded.name != excluded.chat_id THEN excluded.name ELSE chats.name END,
                           community_jid = excluded.community_jid,
                           community_name = excluded.community_name,
                           is_announcement = excluded.is_announcement",
                    )
                    .bind(account_id)
                    .bind(chat_id)
                    .bind(display)
                    .bind(&comm.jid)
                    .bind(if comm.name.trim().is_empty() { None } else { Some(comm.name.as_str()) })
                    .bind(if is_ann { 1i64 } else { 0i64 })
                    .execute(&mut *tx)
                    .await?;
                }
            }
        }
        tx.commit().await?;
        Ok(())
    }

    /// Pohon komunitas tersimpan, agar halaman komunitas tampil seketika dan
    /// tetap ada walau fetch live gagal.
    pub async fn list_communities(
        &self,
        account_id: &str,
    ) -> Result<Vec<CommunitySummary>, StorageError> {
        let rows = sqlx::query(
            "SELECT community_jid, name, description, announcement_jid, announcement_name, announcement_joined, last_error
             FROM communities WHERE account_id = ?1 ORDER BY name ASC, community_jid ASC",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await?;
        let mut out: Vec<CommunitySummary> = Vec::with_capacity(rows.len());
        for row in &rows {
            out.push(CommunitySummary {
                jid: row.try_get("community_jid")?,
                name: row.try_get("name")?,
                description: row.try_get("description")?,
                announcement_jid: row.try_get("announcement_jid")?,
                announcement_name: row.try_get("announcement_name")?,
                announcement_joined: row.try_get::<i64, _>("announcement_joined")? != 0,
                joined_subgroups: Vec::new(),
                joined_subgroup_details: Vec::new(),
                joinable_subgroups: Vec::new(),
                error: row.try_get("last_error")?,
            });
        }
        let sub_rows = sqlx::query(
            "SELECT community_jid, subgroup_jid, name, description, participant_count, is_announcement, joined
             FROM community_subgroups WHERE account_id = ?1 ORDER BY name ASC, subgroup_jid ASC",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await?;
        for row in &sub_rows {
            let comm_jid: String = row.try_get("community_jid")?;
            let Some(comm) = out.iter_mut().find(|c| c.jid == comm_jid) else {
                continue;
            };
            let is_ann = row.try_get::<i64, _>("is_announcement")? != 0;
            if is_ann {
                continue;
            }
            let joined = row.try_get::<i64, _>("joined")? != 0;
            let meta = GroupMetadata {
                chat_id: row.try_get("subgroup_jid")?,
                name: row.try_get("name")?,
                description: row.try_get("description")?,
                community_jid: Some(comm.jid.clone()),
                community_name: if comm.name.trim().is_empty() {
                    None
                } else {
                    Some(comm.name.clone())
                },
                participant_count: row.try_get::<i64, _>("participant_count")?.max(0) as usize,
                ..Default::default()
            };
            if joined {
                comm.joined_subgroups.push(meta.chat_id.clone());
                comm.joined_subgroup_details.push(meta);
            } else {
                comm.joinable_subgroups.push(meta);
            }
        }
        Ok(out)
    }

    /// Ganti cache daftar terblokir akun dengan hasil GetBlocklist
    /// engine (sumber kebenaran tetap WhatsApp).
    pub async fn replace_blocked_contacts(
        &self,
        account_id: &str,
        contacts: &[wahadesk_core::BlockedContact],
    ) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM blocked_contacts WHERE account_id = ?")
            .bind(account_id)
            .execute(&mut *tx)
            .await?;
        let now = chrono::Utc::now().timestamp();
        for c in contacts {
            sqlx::query(
                "INSERT OR REPLACE INTO blocked_contacts (account_id, contact_jid, name, phone, updated_at) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(account_id)
            .bind(&c.jid)
            .bind(&c.name)
            .bind(&c.phone)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn list_blocked_contacts(
        &self,
        account_id: &str,
    ) -> Result<Vec<wahadesk_core::BlockedContact>, StorageError> {
        let rows: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT contact_jid, name, phone FROM blocked_contacts WHERE account_id = ? ORDER BY name, contact_jid",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(jid, name, phone)| wahadesk_core::BlockedContact {
                jid,
                name,
                phone,
                blocked: true,
            })
            .collect())
    }

    pub async fn clear_chat_messages(
        &self,
        account_id: &str,
        chat_id: &str,
    ) -> Result<u64, StorageError> {
        let mut tx = self.pool.begin().await?;
        let deleted = sqlx::query("DELETE FROM messages WHERE account_id = ?1 AND chat_id = ?2")
            .bind(account_id)
            .bind(chat_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        sqlx::query(
            "UPDATE chats SET last_message_preview = NULL, unread_count = 0 WHERE account_id = ?1 AND chat_id = ?2",
        )
        .bind(account_id)
        .bind(chat_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(deleted)
    }

    pub async fn set_message_starred(
        &self,
        account_id: &str,
        message_id: &str,
        is_starred: bool,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "UPDATE messages SET is_starred = ?3 WHERE account_id = ?1 AND message_id = ?2",
        )
        .bind(account_id)
        .bind(message_id)
        .bind(if is_starred { 1i64 } else { 0i64 })
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn update_message_ack(
        &self,
        account_id: &str,
        message_id: &str,
        ack: i64,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "UPDATE messages SET ack = MAX(ack, ?3) WHERE account_id = ?1 AND message_id = ?2",
        )
        .bind(account_id)
        .bind(message_id)
        .bind(ack)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Reaksi masuk (event message.reaction): simpan emoji sasaran;
    /// `None` = reaksi dicabut.
    pub async fn update_message_reaction(
        &self,
        account_id: &str,
        message_id: &str,
        emoji: Option<&str>,
    ) -> Result<(), StorageError> {
        sqlx::query("UPDATE messages SET reaction = ?3 WHERE account_id = ?1 AND message_id = ?2")
            .bind(account_id)
            .bind(message_id)
            .bind(emoji)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Hapus baris pesan lokal (setelah hapus-untuk-semua terkonfirmasi
    /// engine, atau pembersihan lokal eksplisit).
    pub async fn delete_message_local(
        &self,
        account_id: &str,
        message_id: &str,
    ) -> Result<u64, StorageError> {
        let n = sqlx::query("DELETE FROM messages WHERE account_id = ?1 AND message_id = ?2")
            .bind(account_id)
            .bind(message_id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(n)
    }

    fn hidden_messages_key(account_id: &str) -> String {
        format!("hidden_messages:{account_id}")
    }

    /// Tombstone persisten "sembunyikan di komputer ini": id pesan
    /// disimpan di app_settings (tanpa migrasi baru) dan disaring dari
    /// list_messages, jadi tidak muncul lagi setelah restart/backfill.
    /// Pesan tetap ada di WhatsApp; ini bukan hapus-untuk-semua.
    pub async fn hide_messages_local(
        &self,
        account_id: &str,
        message_ids: &[String],
    ) -> Result<(), StorageError> {
        let mut hidden = self.hidden_message_ids(account_id).await?;
        for id in message_ids {
            if !hidden.contains(id) {
                hidden.push(id.clone());
            }
        }
        let value = hidden.join("\n");
        self.set_setting(&Self::hidden_messages_key(account_id), &value)
            .await
    }

    pub async fn hidden_message_ids(&self, account_id: &str) -> Result<Vec<String>, StorageError> {
        let raw = self
            .get_setting(&Self::hidden_messages_key(account_id))
            .await?;
        Ok(raw
            .map(|v| {
                v.lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default())
    }

    // -------------------------------------------------------------------------
    // F2-02 & F2-04: Persistent Labels & Chat-Label mapping
    // -------------------------------------------------------------------------

    pub async fn seed_default_labels(&self, account_id: &str) -> Result<(), StorageError> {
        let now = Utc::now().timestamp();
        for (idx, (name, color)) in DEFAULT_SEED_LABELS.iter().enumerate() {
            let id = format!("lbl-{account_id}-{idx}");
            sqlx::query(
                "INSERT OR IGNORE INTO labels (id, account_id, name, color_hex, is_local, created_at)
                 VALUES (?1, ?2, ?3, ?4, 1, ?5)",
            )
            .bind(id)
            .bind(account_id)
            .bind(name)
            .bind(color)
            .bind(now + idx as i64)
            .execute(&self.pool)
            .await?;
        }
        Ok(())
    }

    pub async fn list_labels(&self, account_id: &str) -> Result<Vec<ChatLabel>, StorageError> {
        let rows = sqlx::query(
            "SELECT id, account_id, name, color_hex, is_local, created_at
             FROM labels WHERE account_id = ?1 ORDER BY created_at ASC, name ASC",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(ChatLabel {
                id: row.try_get("id")?,
                account_id: row.try_get("account_id")?,
                name: row.try_get("name")?,
                color_hex: row.try_get("color_hex")?,
                is_local: row.try_get::<i64, _>("is_local")? != 0,
                created_at: row.try_get("created_at")?,
            });
        }
        Ok(out)
    }

    pub async fn create_label(
        &self,
        account_id: &str,
        name: &str,
        color_hex: &str,
    ) -> Result<ChatLabel, StorageError> {
        let trimmed = name.trim();
        let id = format!("lbl-{}", Uuid::new_v4());
        let now = Utc::now().timestamp();
        sqlx::query(
            "INSERT INTO labels (id, account_id, name, color_hex, is_local, created_at)
             VALUES (?1, ?2, ?3, ?4, 1, ?5)",
        )
        .bind(&id)
        .bind(account_id)
        .bind(trimmed)
        .bind(color_hex)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(ChatLabel {
            id,
            account_id: account_id.to_string(),
            name: trimmed.to_string(),
            color_hex: color_hex.to_string(),
            is_local: true,
            created_at: now,
        })
    }

    pub async fn delete_label(&self, account_id: &str, label_id: &str) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM labels WHERE account_id = ?1 AND id = ?2")
            .bind(account_id)
            .bind(label_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Toggles assignment of `label_id` on `chat_id`. Returns `true` if now assigned, `false` if removed.
    pub async fn toggle_chat_label(
        &self,
        account_id: &str,
        chat_id: &str,
        label_id: &str,
    ) -> Result<bool, StorageError> {
        let existing: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM chat_labels WHERE account_id = ?1 AND chat_id = ?2 AND label_id = ?3",
        )
        .bind(account_id)
        .bind(chat_id)
        .bind(label_id)
        .fetch_optional(&self.pool)
        .await?;

        if existing.is_some() {
            sqlx::query(
                "DELETE FROM chat_labels WHERE account_id = ?1 AND chat_id = ?2 AND label_id = ?3",
            )
            .bind(account_id)
            .bind(chat_id)
            .bind(label_id)
            .execute(&self.pool)
            .await?;
            Ok(false)
        } else {
            sqlx::query(
                "INSERT INTO chat_labels (account_id, chat_id, label_id, assigned_at) VALUES (?1, ?2, ?3, ?4)",
            )
            .bind(account_id)
            .bind(chat_id)
            .bind(label_id)
            .bind(Utc::now().timestamp())
            .execute(&self.pool)
            .await?;
            Ok(true)
        }
    }

    pub async fn list_chat_labels_map(
        &self,
        account_id: &str,
    ) -> Result<HashMap<String, Vec<String>>, StorageError> {
        let rows = sqlx::query(
            "SELECT cl.chat_id, l.name
             FROM chat_labels cl
             INNER JOIN labels l ON l.id = cl.label_id
             WHERE cl.account_id = ?1",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await?;

        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        for row in rows {
            let cid: String = row.try_get("chat_id")?;
            let name: String = row.try_get("name")?;
            map.entry(cid).or_default().push(name);
        }
        Ok(map)
    }

    // -------------------------------------------------------------------------
    // F2-04 & F7-05: Cross-chat Media Hub query (keyset pagination, locked exclusion)
    // -------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub async fn list_media_hub_items(
        &self,
        account_id: &str,
        chat_id: Option<&str>,
        tab: MediaHubTabKind,
        query: Option<&str>,
        sort: MediaHubSort,
        cursor_ts: Option<i64>,
        limit: i64,
    ) -> Result<Vec<MediaHubItem>, StorageError> {
        let capped_limit = limit.clamp(1, MAX_PAGE_SIZE);
        let q_pattern = query
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|q| format!("%{}%", q.replace('%', "\\%").replace('_', "\\_")));

        let type_clause = match tab {
            MediaHubTabKind::Media => "m.msg_type IN ('image', 'video', 'gif', 'sticker')",
            MediaHubTabKind::Documents => "m.msg_type = 'document'",
            MediaHubTabKind::Links => "(m.body LIKE '%https://%' OR m.body LIKE '%http://%')",
        };

        // When browsing global Media Hub (`chat_id.is_none()`), always exclude locked chats (F7-05).
        let chat_clause = if chat_id.is_some() {
            "m.chat_id = ?2"
        } else {
            "COALESCE(c.is_locked, 0) = 0"
        };

        let cursor_clause = match (cursor_ts, sort) {
            (Some(_), MediaHubSort::Oldest) => "AND m.timestamp > ?4",
            (Some(_), _) => "AND m.timestamp < ?4",
            (None, _) => "",
        };

        let order_clause = match sort {
            MediaHubSort::Newest => "m.timestamp DESC, m.message_id DESC",
            MediaHubSort::Oldest => "m.timestamp ASC, m.message_id ASC",
            MediaHubSort::NameAsc => "LOWER(COALESCE(m.file_name, m.body)) ASC, m.timestamp DESC",
            MediaHubSort::SizeDesc => "COALESCE(m.file_size, 0) DESC, m.timestamp DESC",
        };

        let sql = format!(
            "SELECT m.account_id, m.message_id, m.chat_id,
                    COALESCE(c.name, m.chat_id) AS chat_name,
                    m.sender_name, m.msg_type, m.body, m.media_ref,
                    m.file_name, m.file_size, m.mime_type, m.duration_s, m.timestamp
             FROM messages m
             LEFT JOIN chats c ON c.account_id = m.account_id AND c.chat_id = m.chat_id
             WHERE m.account_id = ?1
               AND m.is_view_once = 0
               AND m.is_revoked = 0
               AND {chat_clause}
               AND {type_clause}
               AND (?3 IS NULL OR m.body LIKE ?3 ESCAPE '\\' OR COALESCE(m.file_name, '') LIKE ?3 ESCAPE '\\' OR COALESCE(c.name, '') LIKE ?3 ESCAPE '\\' OR COALESCE(m.sender_name, '') LIKE ?3 ESCAPE '\\')
               {cursor_clause}
             ORDER BY {order_clause}
             LIMIT ?5"
        );

        let rows = sqlx::query(&sql)
            .bind(account_id)
            .bind(chat_id.unwrap_or(""))
            .bind(q_pattern)
            .bind(cursor_ts.unwrap_or(0))
            .bind(capped_limit)
            .fetch_all(&self.pool)
            .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(MediaHubItem {
                account_id: row.try_get("account_id")?,
                message_id: row.try_get("message_id")?,
                chat_id: row.try_get("chat_id")?,
                chat_name: row.try_get("chat_name")?,
                sender_name: row.try_get("sender_name")?,
                msg_type: row.try_get("msg_type")?,
                body: row.try_get("body")?,
                media_ref: row.try_get("media_ref")?,
                file_name: row.try_get("file_name")?,
                file_size_bytes: row.try_get("file_size")?,
                mime_type: row.try_get("mime_type")?,
                duration_s: row.try_get("duration_s")?,
                timestamp: row.try_get("timestamp")?,
            });
        }
        Ok(out)
    }

    // -------------------------------------------------------------------------
    // Messages CRUD + View-Once / Ephemeral enforcement (F2-07)
    // -------------------------------------------------------------------------

    /// Idempotent message upsert keyed by `(account_id, message_id)` (FR-007, FR-009).
    /// Enforces F2-07: view-once messages are NEVER persisted locally.
    pub async fn upsert_message(&self, msg: &Message) -> Result<(), StorageError> {
        if msg.is_view_once {
            return Ok(());
        }
        let mut tx = self.pool.begin().await?;
        Self::upsert_message_with_tx(&mut tx, msg).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn upsert_message_with_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        msg: &Message,
    ) -> Result<(), StorageError> {
        // F2-07 hard defense-in-depth: never persist view-once content locally.
        if msg.is_view_once {
            return Ok(());
        }
        // Identity guards (issue 1+2): placeholder sender names never
        // overwrite a real stored name, real incoming heals digit names,
        // phones fabricated from LID digits drop.
        let existing: Option<(Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT sender_name, sender_phone, quoted_sender FROM messages
             WHERE account_id = ?1 AND message_id = ?2",
        )
        .bind(&msg.account_id)
        .bind(&msg.message_id)
        .fetch_optional(&mut **tx)
        .await?;
        let sender_key = msg.sender_jid.as_deref().unwrap_or(&msg.chat_id);
        let final_sender_name: Option<String> = match (&existing, &msg.sender_name) {
            (Some((Some(old), _, _)), Some(incoming)) => {
                Some(better_display_name(old, incoming, sender_key))
            }
            (_, Some(incoming)) => Some(incoming.clone()),
            (Some((old, _, _)), None) => old.clone(),
            _ => None,
        };
        let lid_fabricated = |phone: &str| -> bool {
            msg.sender_jid
                .as_deref()
                .map(|jid| {
                    is_lid_jid(jid)
                        && phone.chars().filter(|c| c.is_ascii_digit()).collect::<String>()
                            == jid_user(jid)
                })
                .unwrap_or(false)
        };
        let final_sender_phone: Option<String> = msg
            .sender_phone
            .clone()
            .filter(|p| !lid_fabricated(p))
            .or_else(|| {
                existing
                    .as_ref()
                    .and_then(|(_, phone, _)| phone.clone())
                    .filter(|p| !lid_fabricated(p))
            });
        let final_quoted_sender: Option<String> = match (&existing, &msg.quoted_sender) {
            (Some((_, _, Some(old))), Some(incoming)) => {
                Some(better_display_name(old, incoming, ""))
            }
            (_, Some(incoming)) => Some(incoming.clone()),
            (Some((_, _, old)), None) => old.clone(),
            _ => None,
        };
        sqlx::query(
            "INSERT INTO messages (account_id, message_id, chat_id, direction, msg_type, body, media_ref, ack, timestamp, is_edited, is_revoked, sender_jid, sender_name, sender_phone, quoted_id, quoted_sender, quoted_body, reaction, is_starred, file_name, file_size, mime_type, duration_s, is_view_once, expires_at, is_forwarded, forwarding_score, pinned_until)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, 0, ?24, ?25, ?26, ?27)
             ON CONFLICT(account_id, message_id) DO UPDATE SET
               msg_type = CASE WHEN messages.is_revoked = 1 AND excluded.is_revoked = 0 THEN messages.msg_type ELSE excluded.msg_type END,
               body = CASE WHEN messages.is_revoked = 1 AND excluded.is_revoked = 0 THEN messages.body ELSE excluded.body END,
               media_ref = COALESCE(excluded.media_ref, messages.media_ref),
               ack = MAX(messages.ack, excluded.ack),
               is_edited = MAX(messages.is_edited, excluded.is_edited),
               is_revoked = MAX(messages.is_revoked, excluded.is_revoked),
               sender_jid = COALESCE(excluded.sender_jid, messages.sender_jid),
               sender_name = excluded.sender_name,
               sender_phone = excluded.sender_phone,
               quoted_id = COALESCE(excluded.quoted_id, messages.quoted_id),
               quoted_sender = excluded.quoted_sender,
               quoted_body = COALESCE(excluded.quoted_body, messages.quoted_body),
               reaction = COALESCE(excluded.reaction, messages.reaction),
               is_starred = MAX(messages.is_starred, excluded.is_starred),
               file_name = COALESCE(excluded.file_name, messages.file_name),
               file_size = COALESCE(excluded.file_size, messages.file_size),
               mime_type = COALESCE(excluded.mime_type, messages.mime_type),
               duration_s = COALESCE(excluded.duration_s, messages.duration_s),
               expires_at = COALESCE(excluded.expires_at, messages.expires_at),
               is_forwarded = MAX(messages.is_forwarded, excluded.is_forwarded),
               forwarding_score = MAX(messages.forwarding_score, excluded.forwarding_score),
               pinned_until = COALESCE(excluded.pinned_until, messages.pinned_until)",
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
        .bind(&final_sender_name)
        .bind(&final_sender_phone)
        .bind(&msg.quoted_id)
        .bind(&final_quoted_sender)
        .bind(&msg.quoted_body)
        .bind(&msg.reaction)
        .bind(if msg.is_starred { 1i64 } else { 0i64 })
        .bind(&msg.file_name)
        .bind(msg.file_size)
        .bind(&msg.mime_type)
        .bind(msg.duration_s)
        .bind(msg.expires_at)
        .bind(if msg.is_forwarded { 1i64 } else { 0i64 })
        .bind(msg.forwarding_score)
        .bind(msg.pinned_until)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    async fn upsert_chat_from_message_with_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        msg: &Message,
        contact_name: Option<&str>,
        is_active_chat: bool,
    ) -> Result<(), StorageError> {
        let inbound = msg.direction == MessageDirection::Inbound;
        let unread_delta: i64 = if inbound && !is_active_chat { 1 } else { 0 };
        let active_flag: i64 = if is_active_chat { 1 } else { 0 };
        let candidate_owned;
        let candidate_name = match contact_name.map(str::trim).filter(|s| !s.is_empty()) {
            Some(name) if !is_placeholder_name(name, &msg.chat_id) => name,
            _ => {
                candidate_owned = display_label_for_jid(&msg.chat_id);
                &candidate_owned
            }
        };
        let existing_name: Option<String> =
            sqlx::query_scalar("SELECT name FROM chats WHERE account_id = ?1 AND chat_id = ?2")
                .bind(&msg.account_id)
                .bind(&msg.chat_id)
                .fetch_optional(&mut **tx)
                .await?;
        let final_name = match existing_name.as_deref() {
            Some(existing) => better_display_name(existing, candidate_name, &msg.chat_id),
            None => candidate_name.to_string(),
        };
        let is_channel: i64 = if msg.chat_id.ends_with("@newsletter") {
            1
        } else {
            0
        };

        sqlx::query(
            "INSERT INTO chats (account_id, chat_id, name, unread_count, last_message_ts, last_message_preview, picture_ref, is_archived, is_pinned, is_channel)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, 0, 0, ?7)
             ON CONFLICT(account_id, chat_id) DO UPDATE SET
               name = excluded.name,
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
        .bind(&final_name)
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

    pub async fn process_incoming_message_tx(
        &self,
        account_id: &str,
        event_id: &str,
        seen_at_ts: i64,
        msg: &Message,
        contact_name: Option<&str>,
        is_active_chat: bool,
    ) -> Result<bool, StorageError> {
        if msg.is_view_once {
            return Ok(false);
        }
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

    pub async fn process_message_mutation_tx(
        &self,
        account_id: &str,
        event_id: &str,
        seen_at_ts: i64,
        msg: &Message,
    ) -> Result<bool, StorageError> {
        if msg.is_view_once {
            return Ok(false);
        }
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

    /// Paginated conversation history capped at `MAX_PAGE_SIZE` messages per page.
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
            "SELECT account_id, message_id, chat_id, direction, msg_type, body, media_ref, ack, timestamp, is_edited, is_revoked, sender_jid, sender_name, sender_phone, quoted_id, quoted_sender, quoted_body, reaction, is_starred, file_name, file_size, mime_type, duration_s, is_view_once, expires_at, is_forwarded, forwarding_score, pinned_until
             FROM messages
             WHERE account_id = ?1 AND chat_id = ?2 AND is_view_once = 0
             ORDER BY timestamp DESC
             LIMIT ?3 OFFSET ?4",
        )
        .bind(account_id)
        .bind(chat_id)
        .bind(capped_limit)
        .bind(safe_offset)
        .fetch_all(&self.pool)
        .await?;

        let hidden: std::collections::HashSet<String> = self
            .hidden_message_ids(account_id)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect();
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let msg = Self::row_to_message(&row)?;
            if !hidden.contains(&msg.message_id) {
                out.push(msg);
            }
        }
        out.reverse();
        Ok(out)
    }

    /// Keyset-paginated older messages (`timestamp < before_ts`) for fast large-chat scrolling (§3.7).
    pub async fn list_messages_before(
        &self,
        account_id: &str,
        chat_id: &str,
        before_ts: i64,
        limit: i64,
    ) -> Result<Vec<Message>, StorageError> {
        let capped_limit = limit.clamp(1, MAX_PAGE_SIZE);
        let rows = sqlx::query(
            "SELECT account_id, message_id, chat_id, direction, msg_type, body, media_ref, ack, timestamp, is_edited, is_revoked, sender_jid, sender_name, sender_phone, quoted_id, quoted_sender, quoted_body, reaction, is_starred, file_name, file_size, mime_type, duration_s, is_view_once, expires_at, is_forwarded, forwarding_score, pinned_until
             FROM messages
             WHERE account_id = ?1 AND chat_id = ?2 AND is_view_once = 0 AND timestamp < ?3
             ORDER BY timestamp DESC
             LIMIT ?4",
        )
        .bind(account_id)
        .bind(chat_id)
        .bind(before_ts)
        .bind(capped_limit)
        .fetch_all(&self.pool)
        .await?;

        let hidden: std::collections::HashSet<String> = self
            .hidden_message_ids(account_id)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect();
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let msg = Self::row_to_message(&row)?;
            if !hidden.contains(&msg.message_id) {
                out.push(msg);
            }
        }
        out.reverse();
        Ok(out)
    }

    /// Seperti list_messages_before tetapi cursor (timestamp,
    /// message_id) agar pesan se-detik yang sama tidak terlewat/
    /// terduplikat saat memuat riwayat lebih lama.
    pub async fn list_messages_before_cursor(
        &self,
        account_id: &str,
        chat_id: &str,
        before_ts: i64,
        before_id: &str,
        limit: i64,
    ) -> Result<Vec<Message>, StorageError> {
        let capped_limit = limit.clamp(1, MAX_PAGE_SIZE);
        let rows = sqlx::query(
            "SELECT account_id, message_id, chat_id, direction, msg_type, body, media_ref, ack, timestamp, is_edited, is_revoked, sender_jid, sender_name, sender_phone, quoted_id, quoted_sender, quoted_body, reaction, is_starred, file_name, file_size, mime_type, duration_s, is_view_once, expires_at
             FROM messages
             WHERE account_id = ?1 AND chat_id = ?2 AND is_view_once = 0
               AND (timestamp < ?3 OR (timestamp = ?3 AND message_id < ?4))
             ORDER BY timestamp DESC, message_id DESC
             LIMIT ?5",
        )
        .bind(account_id)
        .bind(chat_id)
        .bind(before_ts)
        .bind(before_id)
        .bind(capped_limit)
        .fetch_all(&self.pool)
        .await?;
        let hidden: std::collections::HashSet<String> = self
            .hidden_message_ids(account_id)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect();
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let msg = Self::row_to_message(&row)?;
            if !hidden.contains(&msg.message_id) {
                out.push(msg);
            }
        }
        out.reverse();
        Ok(out)
    }

    /// Pencarian lokal + total kecocokan, agar UI jujur soal
    /// cakupan ("50 dari N hasil di riwayat tersimpan lokal").
    /// Mencari seluruh riwayat yang sudah termuat/tersinkron ke
    /// storage, termasuk halaman lama hasil paginasi.
    pub async fn search_messages_with_total(
        &self,
        account_id: &str,
        query_text: &str,
        limit: i64,
    ) -> Result<(Vec<Message>, i64), StorageError> {
        let pattern = format!("%{}%", query_text.replace('%', "\\%").replace('_', "\\_"));
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM messages WHERE account_id = ?1 AND is_view_once = 0 AND body LIKE ?2 ESCAPE '\\'",
        )
        .bind(account_id)
        .bind(&pattern)
        .fetch_one(&self.pool)
        .await?;
        let results = self.search_messages(account_id, query_text, limit).await?;
        Ok((results, total))
    }

    /// Parameterized local LIKE search across cached messages (FR-013, BOLA-safe).
    pub async fn search_messages(
        &self,
        account_id: &str,
        query_text: &str,
        limit: i64,
    ) -> Result<Vec<Message>, StorageError> {
        let pattern = format!("%{}%", query_text.replace('%', "\\%").replace('_', "\\_"));
        let capped_limit = limit.clamp(1, MAX_PAGE_SIZE);

        let rows = sqlx::query(
            "SELECT account_id, message_id, chat_id, direction, msg_type, body, media_ref, ack, timestamp, is_edited, is_revoked, sender_jid, sender_name, sender_phone, quoted_id, quoted_sender, quoted_body, reaction, is_starred, file_name, file_size, mime_type, duration_s, is_view_once, expires_at, is_forwarded, forwarding_score, pinned_until
             FROM messages
             WHERE account_id = ?1 AND is_view_once = 0 AND body LIKE ?2 ESCAPE '\\'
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
            out.push(Self::row_to_message(&row)?);
        }
        Ok(out)
    }

    /// Full-text search via `messages_fts` (SQLite FTS5) with safe phrase escaping (§3.7, F2-07).
    pub async fn search_messages_fts(
        &self,
        account_id: &str,
        query_text: &str,
        exclude_locked: bool,
        limit: i64,
    ) -> Result<Vec<Message>, StorageError> {
        let terms: Vec<String> = query_text
            .split_whitespace()
            .map(|tok| {
                let clean: String = tok
                    .chars()
                    .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
                    .collect();
                clean
            })
            .filter(|s| !s.is_empty())
            .map(|s| format!("\"{s}\"*"))
            .collect();
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let fts_query = terms.join(" AND ");
        let capped_limit = limit.clamp(1, MAX_PAGE_SIZE);

        let lock_clause = if exclude_locked {
            "AND COALESCE(c.is_locked, 0) = 0"
        } else {
            ""
        };
        let sql = format!(
            "SELECT m.account_id, m.message_id, m.chat_id, m.direction, m.msg_type, m.body, m.media_ref, m.ack, m.timestamp, m.is_edited, m.is_revoked, m.sender_jid, m.sender_name, m.sender_phone, m.quoted_id, m.quoted_sender, m.quoted_body, m.reaction, m.is_starred, m.file_name, m.file_size, m.mime_type, m.duration_s, m.is_view_once, m.expires_at, m.is_forwarded, m.forwarding_score, m.pinned_until
             FROM messages_fts f
             INNER JOIN messages m ON m.account_id = f.account_id AND m.message_id = f.message_id
             LEFT JOIN chats c ON c.account_id = m.account_id AND c.chat_id = m.chat_id
             WHERE f.account_id = ?1
               AND messages_fts MATCH ?2
               AND m.is_view_once = 0
               {lock_clause}
             ORDER BY m.timestamp DESC
             LIMIT ?3"
        );

        let rows = sqlx::query(&sql)
            .bind(account_id)
            .bind(fts_query)
            .bind(capped_limit)
            .fetch_all(&self.pool)
            .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(Self::row_to_message(&row)?);
        }
        Ok(out)
    }

    /// F2-07: Deletes locally expired ephemeral messages (FTS5 delete trigger removes index rows automatically).
    pub async fn purge_expired_messages(&self, now_ts: i64) -> Result<u64, StorageError> {
        let deleted =
            sqlx::query("DELETE FROM messages WHERE expires_at IS NOT NULL AND expires_at <= ?1")
                .bind(now_ts)
                .execute(&self.pool)
                .await?
                .rows_affected();
        Ok(deleted)
    }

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

    // -------------------------------------------------------------------------
    // F8-08 / Migration 0005: AI Assistant providers, policies, audit, schedules
    // -------------------------------------------------------------------------

    pub async fn upsert_ai_provider(&self, rec: &AiProviderRecord) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO ai_providers (id, name, kind, base_url, model, secret_ref, supports_tools, consented_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               kind = excluded.kind,
               base_url = excluded.base_url,
               model = excluded.model,
               secret_ref = excluded.secret_ref,
               supports_tools = excluded.supports_tools,
               consented_at = COALESCE(excluded.consented_at, ai_providers.consented_at)",
        )
        .bind(&rec.id)
        .bind(&rec.name)
        .bind(&rec.kind)
        .bind(&rec.base_url)
        .bind(&rec.model)
        .bind(&rec.secret_ref)
        .bind(if rec.supports_tools { 1i64 } else { 0i64 })
        .bind(rec.consented_at)
        .bind(rec.created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_ai_providers(&self) -> Result<Vec<AiProviderRecord>, StorageError> {
        let rows = sqlx::query(
            "SELECT id, name, kind, base_url, model, secret_ref, supports_tools, consented_at, created_at
             FROM ai_providers ORDER BY created_at ASC",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push(AiProviderRecord {
                id: r.try_get("id")?,
                name: r.try_get("name")?,
                kind: r.try_get("kind")?,
                base_url: r.try_get("base_url")?,
                model: r.try_get("model")?,
                secret_ref: r.try_get("secret_ref")?,
                supports_tools: r.try_get::<i64, _>("supports_tools")? != 0,
                consented_at: r.try_get("consented_at")?,
                created_at: r.try_get("created_at")?,
            });
        }
        Ok(out)
    }

    pub async fn delete_ai_provider(&self, id: &str) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM ai_providers WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn upsert_tool_policy(
        &self,
        account_id: &str,
        tool_name: &str,
        mode: &str,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO ai_tool_policy (account_id, tool_name, mode, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(account_id, tool_name) DO UPDATE SET
               mode = excluded.mode,
               updated_at = excluded.updated_at",
        )
        .bind(account_id)
        .bind(tool_name)
        .bind(mode)
        .bind(Utc::now().timestamp())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_tool_policies(
        &self,
        account_id: &str,
    ) -> Result<HashMap<String, String>, StorageError> {
        let rows = sqlx::query("SELECT tool_name, mode FROM ai_tool_policy WHERE account_id = ?1")
            .bind(account_id)
            .fetch_all(&self.pool)
            .await?;
        let mut out = HashMap::new();
        for r in rows {
            out.insert(r.try_get("tool_name")?, r.try_get("mode")?);
        }
        Ok(out)
    }

    pub async fn append_ai_audit(&self, rec: &AiAuditRecord) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO ai_audit (id, account_id, session_id, tool_name, args_summary, decision, outcome, provider_name, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )
        .bind(&rec.id)
        .bind(&rec.account_id)
        .bind(&rec.session_id)
        .bind(&rec.tool_name)
        .bind(&rec.args_summary)
        .bind(&rec.decision)
        .bind(&rec.outcome)
        .bind(&rec.provider_name)
        .bind(rec.created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_ai_audit(
        &self,
        account_id: &str,
        limit: i64,
    ) -> Result<Vec<AiAuditRecord>, StorageError> {
        let rows = sqlx::query(
            "SELECT id, account_id, session_id, tool_name, args_summary, decision, outcome, provider_name, created_at
             FROM ai_audit WHERE account_id = ?1 ORDER BY created_at DESC LIMIT ?2",
        )
        .bind(account_id)
        .bind(limit.clamp(1, 500))
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push(AiAuditRecord {
                id: r.try_get("id")?,
                account_id: r.try_get("account_id")?,
                session_id: r.try_get("session_id")?,
                tool_name: r.try_get("tool_name")?,
                args_summary: r.try_get("args_summary")?,
                decision: r.try_get("decision")?,
                outcome: r.try_get("outcome")?,
                provider_name: r.try_get("provider_name")?,
                created_at: r.try_get("created_at")?,
            });
        }
        Ok(out)
    }

    pub async fn clear_ai_audit(&self, account_id: &str) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM ai_audit WHERE account_id = ?1")
            .bind(account_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn clear_assistant_history(&self, account_id: &str) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM ai_sessions WHERE account_id = ?1")
            .bind(account_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn create_scheduled_message(
        &self,
        rec: &ScheduledMessageRecord,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO scheduled_messages (id, account_id, chat_id, body, send_at, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )
        .bind(&rec.id)
        .bind(&rec.account_id)
        .bind(&rec.chat_id)
        .bind(&rec.body)
        .bind(rec.send_at)
        .bind(&rec.status)
        .bind(rec.created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_due_scheduled_messages(
        &self,
        now_ts: i64,
    ) -> Result<Vec<ScheduledMessageRecord>, StorageError> {
        let rows = sqlx::query(
            "SELECT id, account_id, chat_id, body, send_at, status, created_at
             FROM scheduled_messages WHERE status = 'pending' AND send_at <= ?1 ORDER BY send_at ASC",
        )
        .bind(now_ts)
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push(ScheduledMessageRecord {
                id: r.try_get("id")?,
                account_id: r.try_get("account_id")?,
                chat_id: r.try_get("chat_id")?,
                body: r.try_get("body")?,
                send_at: r.try_get("send_at")?,
                status: r.try_get("status")?,
                created_at: r.try_get("created_at")?,
            });
        }
        Ok(out)
    }

    pub async fn mark_scheduled_message_status(
        &self,
        id: &str,
        status: &str,
    ) -> Result<(), StorageError> {
        sqlx::query("UPDATE scheduled_messages SET status = ?2 WHERE id = ?1")
            .bind(id)
            .bind(status)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // =========================================================================
    // F10-06: Calls History CRUD (Migration 0006)
    // =========================================================================

    pub async fn upsert_call_record(&self, rec: &CallRecord) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO calls (id, account_id, call_id, peer_jid, peer_name, direction, is_video, is_group, started_at, duration_s, outcome)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(account_id, call_id) DO UPDATE SET
               peer_name = excluded.peer_name,
               is_video = excluded.is_video,
               duration_s = excluded.duration_s,
               outcome = excluded.outcome",
        )
        .bind(&rec.id)
        .bind(&rec.account_id)
        .bind(&rec.call_id)
        .bind(&rec.peer_jid)
        .bind(&rec.peer_name)
        .bind(&rec.direction)
        .bind(if rec.is_video { 1i64 } else { 0i64 })
        .bind(if rec.is_group { 1i64 } else { 0i64 })
        .bind(rec.started_at)
        .bind(rec.duration_s)
        .bind(&rec.outcome)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_calls(
        &self,
        account_id: &str,
        limit: i64,
    ) -> Result<Vec<CallRecord>, StorageError> {
        let capped = limit.clamp(1, MAX_PAGE_SIZE);
        let rows = sqlx::query(
            "SELECT id, account_id, call_id, peer_jid, peer_name, direction, is_video, is_group, started_at, duration_s, outcome
             FROM calls
             WHERE account_id = ?1
             ORDER BY started_at DESC
             LIMIT ?2",
        )
        .bind(account_id)
        .bind(capped)
        .fetch_all(&self.pool)
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push(CallRecord {
                id: r.try_get("id")?,
                account_id: r.try_get("account_id")?,
                call_id: r.try_get("call_id")?,
                peer_jid: r.try_get("peer_jid")?,
                peer_name: r.try_get("peer_name")?,
                direction: r.try_get("direction")?,
                is_video: r.try_get::<i64, _>("is_video")? != 0,
                is_group: r.try_get::<i64, _>("is_group")? != 0,
                started_at: r.try_get("started_at")?,
                duration_s: r.try_get("duration_s")?,
                outcome: r.try_get("outcome")?,
            });
        }
        Ok(out)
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

    fn sample_account(id: &str, inst: &str, me_id: Option<&str>) -> Account {
        Account {
            id: id.into(),
            instance_id: inst.into(),
            session_name: "default".into(),
            me_id: me_id.map(str::to_string),
            display_name: Some("Uji".into()),
            status: "WORKING".into(),
            engine_name: Some("GOWS".into()),
            read_only: false,
            updated_at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn blocked_contacts_cache_round_trip_and_replace() {
        let storage = Storage::open_in_memory().await.unwrap();
        storage
            .upsert_instance(&sample_instance("inst-1"))
            .await
            .unwrap();
        storage
            .upsert_account(&sample_account("acc-1", "inst-1", None))
            .await
            .unwrap();
        let kontak = vec![
            wahadesk_core::BlockedContact {
                jid: "6281200000001@s.whatsapp.net".into(),
                name: "Contoh Satu".into(),
                phone: "+62 812-0000-0001".into(),
                blocked: true,
            },
            wahadesk_core::BlockedContact {
                jid: "6281200000002@s.whatsapp.net".into(),
                name: String::new(),
                phone: "+62 812-0000-0002".into(),
                blocked: true,
            },
        ];
        storage
            .replace_blocked_contacts("acc-1", &kontak)
            .await
            .unwrap();
        let listed = storage.list_blocked_contacts("acc-1").await.unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed.iter().any(|c| c.jid == "6281200000001@s.whatsapp.net"));
        assert!(listed.iter().all(|c| c.blocked));
        // Replace mengosongkan yang lama (buka blokir semua).
        storage.replace_blocked_contacts("acc-1", &[]).await.unwrap();
        assert!(storage
            .list_blocked_contacts("acc-1")
            .await
            .unwrap()
            .is_empty());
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

        storage
            .upsert_account(&sample_account(
                "acc-1",
                "inst-1",
                Some("6280000000001@c.us"),
            ))
            .await
            .unwrap();

        let err = storage
            .upsert_account(&sample_account(
                "acc-2",
                "inst-2",
                Some("6280000000001@c.us"),
            ))
            .await
            .unwrap_err();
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
            .upsert_account(&sample_account(
                "acc-1",
                "inst-1",
                Some("6280000000002@c.us"),
            ))
            .await
            .unwrap();

        let msg = Message {
            account_id: "acc-1".into(),
            message_id: "msg-001".into(),
            chat_id: "6280000000003@c.us".into(),
            direction: MessageDirection::Inbound,
            msg_type: "text".into(),
            body: "Halo dunia".into(),
            ack: 1,
            timestamp: Utc::now().timestamp(),
            ..Default::default()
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
            .list_messages("acc-1", "6280000000003@c.us", 50, 0)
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
            .upsert_account(&sample_account("acc-1", "inst-1", None))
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
                ack: 2,
                timestamp: Utc::now().timestamp(),
                ..Default::default()
            })
            .await
            .unwrap();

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
            .upsert_account(&sample_account(
                "acc-1",
                "inst-1",
                Some("6280000000004@c.us"),
            ))
            .await
            .unwrap();

        storage
            .upsert_chat(&Chat {
                account_id: "acc-1".into(),
                chat_id: "6280000000005@s.whatsapp.net".into(),
                name: "Joko Contoh".into(),
                unread_count: 2,
                last_message_ts: Some(100),
                last_message_preview: Some("Pesan lama".into()),
                is_archived: true,
                is_pinned: true,
                ..Default::default()
            })
            .await
            .unwrap();

        let inbound = Message {
            account_id: "acc-1".into(),
            message_id: "m-new".into(),
            chat_id: "6280000000005@s.whatsapp.net".into(),
            direction: MessageDirection::Inbound,
            msg_type: "text".into(),
            body: "Halo baru".into(),
            ack: 1,
            timestamp: 200,
            ..Default::default()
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
    async fn last_tick_from_stored_message_and_hidden_tombstone_persists() {
        let storage = Storage::open_in_memory().await.unwrap();
        storage
            .upsert_instance(&sample_instance("inst-1"))
            .await
            .unwrap();
        storage
            .upsert_account(&sample_account("acc-1", "inst-1", None))
            .await
            .unwrap();
        storage
            .upsert_chat(&Chat {
                account_id: "acc-1".into(),
                chat_id: "628@c.us".into(),
                name: "Budi".into(),
                last_message_ts: Some(200),
                last_message_preview: Some("keluar".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        for (id, dir, ack, ts) in [
            ("m-in", MessageDirection::Inbound, 0, 100),
            ("m-out", MessageDirection::Outbound, 3, 200),
        ] {
            storage
                .upsert_message(&Message {
                    account_id: "acc-1".into(),
                    message_id: id.into(),
                    chat_id: "628@c.us".into(),
                    direction: dir,
                    msg_type: "text".into(),
                    body: id.into(),
                    ack,
                    timestamp: ts,
                    ..Default::default()
                })
                .await
                .unwrap();
        }
        let chats = storage.list_chats("acc-1", 50, 0).await.unwrap();
        assert_eq!(chats[0].last_message_from_me, Some(true));
        assert_eq!(chats[0].last_tick_ack(), Some(3));
        // Tombstone: disembunyikan lokal, tidak muncul lagi di list.
        storage
            .hide_messages_local("acc-1", &["m-out".to_string()])
            .await
            .unwrap();
        let msgs = storage
            .list_messages("acc-1", "628@c.us", 50, 0)
            .await
            .unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].message_id, "m-in");
        // Reaksi masuk tersimpan/dicabut.
        storage
            .update_message_reaction("acc-1", "m-in", Some("x"))
            .await
            .unwrap();
        let msgs = storage
            .list_messages("acc-1", "628@c.us", 50, 0)
            .await
            .unwrap();
        assert_eq!(msgs[0].reaction.as_deref(), Some("x"));
    }

    #[tokio::test]
    async fn failed_transaction_does_not_mark_event_seen_allowing_retry() {
        let storage = Storage::open_in_memory().await.unwrap();
        let msg = Message {
            account_id: "missing-acc".into(),
            message_id: "m-retry".into(),
            chat_id: "6280000000006@s.whatsapp.net".into(),
            direction: MessageDirection::Inbound,
            msg_type: "text".into(),
            body: "Uji rollback".into(),
            ack: 1,
            timestamp: 300,
            ..Default::default()
        };

        let res = storage
            .process_incoming_message_tx("missing-acc", "evt-retry-1", 300, &msg, None, false)
            .await;
        assert!(res.is_err());

        storage
            .upsert_instance(&sample_instance("inst-1"))
            .await
            .unwrap();
        storage
            .upsert_account(&sample_account("missing-acc", "inst-1", None))
            .await
            .unwrap();

        let replayed = storage
            .process_incoming_message_tx("missing-acc", "evt-retry-1", 300, &msg, None, false)
            .await
            .unwrap();
        assert!(replayed);
    }

    #[tokio::test]
    async fn gerbang_f2_favorites_mute_labels_persist_across_reopen_and_legacy_upgrade_backs_up() {
        let dir = std::env::temp_dir().join(format!("wahadesk_f2_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("cache.db");

        // 1) Simulate a legacy pre-0004 database (only migrations 0001..0003)
        {
            let opts = SqliteConnectOptions::new()
                .filename(&db_path)
                .create_if_missing(true)
                .foreign_keys(true);
            let pool = SqlitePoolOptions::new()
                .max_connections(1)
                .connect_with(opts)
                .await
                .unwrap();
            sqlx::raw_sql(include_str!("../migrations/0001_initial_schema.sql"))
                .execute(&pool)
                .await
                .unwrap();
            sqlx::raw_sql(include_str!("../migrations/0002_chat_flags.sql"))
                .execute(&pool)
                .await
                .unwrap();
            sqlx::raw_sql(include_str!("../migrations/0003_message_sender_quote.sql"))
                .execute(&pool)
                .await
                .unwrap();
            sqlx::query(
                "CREATE TABLE _sqlx_migrations (version BIGINT PRIMARY KEY, description TEXT NOT NULL, installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP, success BOOLEAN NOT NULL, checksum BLOB NOT NULL, execution_time BIGINT NOT NULL)",
            )
            .execute(&pool)
            .await
            .unwrap();
            // Insert dummy legacy migration records matching sqlx migrator checksums
            let migrator = sqlx::migrate!("./migrations");
            for m in migrator.iter().take(3) {
                sqlx::query(
                    "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) VALUES (?1, ?2, 1, ?3, 1)",
                )
                .bind(m.version)
                .bind(&*m.description)
                .bind(&*m.checksum)
                .execute(&pool)
                .await
                .unwrap();
            }
            pool.close().await;
        }

        // 2) Open with Storage::open -> must create automatic pre-v4 backup AND run migration 0004!
        {
            let storage = Storage::open(&db_path).await.unwrap();
            let has_backup = std::fs::read_dir(&dir)
                .unwrap()
                .filter_map(Result::ok)
                .any(|e| e.file_name().to_string_lossy().contains(".pre_v"));
            assert!(has_backup, "Automatic pre-migration backup must be created");

            storage
                .upsert_instance(&sample_instance("inst-1"))
                .await
                .unwrap();
            storage
                .upsert_account(&sample_account(
                    "acc-1",
                    "inst-1",
                    Some("6280000000010@c.us"),
                ))
                .await
                .unwrap();

            // Verify 7 seeded default labels (F2-02)
            let labels = storage.list_labels("acc-1").await.unwrap();
            assert_eq!(labels.len(), 7);
            assert_eq!(labels[0].name, "Pesanan baru");
            assert!(labels.iter().all(|l| l.is_local));

            storage
                .upsert_chat(&Chat {
                    account_id: "acc-1".into(),
                    chat_id: "6280000000011@s.whatsapp.net".into(),
                    name: "Klien Uji".into(),
                    ..Default::default()
                })
                .await
                .unwrap();

            storage
                .set_chat_favorite("acc-1", "6280000000011@s.whatsapp.net", true)
                .await
                .unwrap();
            storage
                .set_chat_muted("acc-1", "6280000000011@s.whatsapp.net", Some(-1))
                .await
                .unwrap();
            let assigned = storage
                .toggle_chat_label("acc-1", "6280000000011@s.whatsapp.net", &labels[0].id)
                .await
                .unwrap();
            assert!(assigned);
        }

        // 3) Reopen fresh Storage instance (simulating app restart) -> verify state survives!
        {
            let reopened = Storage::open(&db_path).await.unwrap();
            let chat = reopened
                .get_chat("acc-1", "6280000000011@s.whatsapp.net")
                .await
                .unwrap()
                .expect("chat persists after restart");
            assert!(chat.is_favorite);
            assert_eq!(chat.muted_until, Some(-1));
            assert!(chat.is_muted_at(Utc::now().timestamp()));

            let lbl_map = reopened.list_chat_labels_map("acc-1").await.unwrap();
            assert_eq!(
                lbl_map.get("6280000000011@s.whatsapp.net"),
                Some(&vec!["Pesanan baru".to_string()])
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn f2_07_view_once_never_stored_and_expired_ephemeral_purged_from_fts() {
        let storage = Storage::open_in_memory().await.unwrap();
        storage
            .upsert_instance(&sample_instance("inst-1"))
            .await
            .unwrap();
        storage
            .upsert_account(&sample_account("acc-1", "inst-1", None))
            .await
            .unwrap();
        storage
            .upsert_chat(&Chat {
                account_id: "acc-1".into(),
                chat_id: "c-ephem".into(),
                name: "Uji Privasi".into(),
                ..Default::default()
            })
            .await
            .unwrap();

        // View-once message must be silently dropped and never stored
        let vo = Message {
            account_id: "acc-1".into(),
            message_id: "m-vo".into(),
            chat_id: "c-ephem".into(),
            direction: MessageDirection::Inbound,
            msg_type: "image".into(),
            body: "rahasia-sekali-lihat".into(),
            timestamp: 1_000,
            is_view_once: true,
            ..Default::default()
        };
        storage.upsert_message(&vo).await.unwrap();
        assert!(storage
            .list_messages("acc-1", "c-ephem", 50, 0)
            .await
            .unwrap()
            .is_empty());
        assert!(storage
            .search_messages_fts("acc-1", "rahasia", true, 50)
            .await
            .unwrap()
            .is_empty());

        // Ephemeral message is indexed before expiry, then purged from both messages and FTS after expiry
        let ephem = Message {
            account_id: "acc-1".into(),
            message_id: "m-ephem".into(),
            chat_id: "c-ephem".into(),
            direction: MessageDirection::Inbound,
            msg_type: "text".into(),
            body: "kode sementara unik alpha99".into(),
            timestamp: 1_000,
            expires_at: Some(1_500),
            ..Default::default()
        };
        storage.upsert_message(&ephem).await.unwrap();
        let before = storage
            .search_messages_fts("acc-1", "alpha99", true, 50)
            .await
            .unwrap();
        assert_eq!(before.len(), 1);

        let purged = storage.purge_expired_messages(1_600).await.unwrap();
        assert_eq!(purged, 1);

        let after_msgs = storage
            .list_messages("acc-1", "c-ephem", 50, 0)
            .await
            .unwrap();
        assert!(after_msgs.is_empty());
        let after_fts = storage
            .search_messages_fts("acc-1", "alpha99", true, 50)
            .await
            .unwrap();
        assert!(after_fts.is_empty());
    }

    #[tokio::test]
    async fn media_hub_global_excludes_locked_chats_and_sorts_cleanly() {
        let storage = Storage::open_in_memory().await.unwrap();
        storage
            .upsert_instance(&sample_instance("inst-1"))
            .await
            .unwrap();
        storage
            .upsert_account(&sample_account("acc-1", "inst-1", None))
            .await
            .unwrap();

        storage
            .upsert_chat(&Chat {
                account_id: "acc-1".into(),
                chat_id: "c-open".into(),
                name: "Terbuka".into(),
                is_locked: false,
                ..Default::default()
            })
            .await
            .unwrap();
        storage
            .upsert_chat(&Chat {
                account_id: "acc-1".into(),
                chat_id: "c-locked".into(),
                name: "Terkunci".into(),
                is_locked: true,
                ..Default::default()
            })
            .await
            .unwrap();

        storage
            .upsert_message(&Message {
                account_id: "acc-1".into(),
                message_id: "d1".into(),
                chat_id: "c-open".into(),
                msg_type: "document".into(),
                body: "Invoice_A.pdf".into(),
                file_name: Some("Invoice_A.pdf".into()),
                file_size: Some(20_480),
                timestamp: 100,
                ..Default::default()
            })
            .await
            .unwrap();
        storage
            .upsert_message(&Message {
                account_id: "acc-1".into(),
                message_id: "d2".into(),
                chat_id: "c-locked".into(),
                msg_type: "document".into(),
                body: "Rahasia.pdf".into(),
                file_name: Some("Rahasia.pdf".into()),
                file_size: Some(99_999),
                timestamp: 200,
                ..Default::default()
            })
            .await
            .unwrap();

        let global_docs = storage
            .list_media_hub_items(
                "acc-1",
                None,
                MediaHubTabKind::Documents,
                None,
                MediaHubSort::SizeDesc,
                None,
                50,
            )
            .await
            .unwrap();
        assert_eq!(global_docs.len(), 1);
        assert_eq!(global_docs[0].message_id, "d1");
        assert_eq!(global_docs[0].chat_name, "Terbuka");
        assert_eq!(global_docs[0].file_size_bytes, Some(20_480));
    }

    #[tokio::test]
    async fn f7_media_hub_and_fts_benchmark_on_large_db() {
        let s = Storage::open_in_memory().await.unwrap();
        let now = Utc::now();
        s.upsert_instance(&WahaInstance {
            id: "inst-b".into(),
            name: "Bench".into(),
            base_url: "http://127.0.0.1:18765".into(),
            kind: ConnectionKind::Local,
            keyring_entry: "k".into(),
            custom_ca_pem_path: None,
            active: true,
            created_at: now,
        })
        .await
        .unwrap();
        s.upsert_account(&Account {
            id: "acc-b".into(),
            instance_id: "inst-b".into(),
            session_name: "default".into(),
            me_id: None,
            display_name: None,
            status: "WORKING".into(),
            engine_name: None,
            read_only: false,
            updated_at: now,
        })
        .await
        .unwrap();

        let mut tx = s.pool().begin().await.unwrap();
        for c in 0..20 {
            let cid = format!("628000000{:04}@s.whatsapp.net", c);
            sqlx::query(
                "INSERT INTO chats (account_id, chat_id, name, unread_count, last_message_ts, is_archived, is_pinned, is_channel, is_locked)
                 VALUES ('acc-b', ?1, ?2, 0, ?3, 0, 0, 0, ?4)",
            )
            .bind(&cid)
            .bind(format!("Chat Bench {c}"))
            .bind(1_700_000_000_i64 + c)
            .bind(if c == 19 { 1i64 } else { 0i64 })
            .execute(&mut *tx)
            .await
            .unwrap();
        }
        for i in 0..5_000_i64 {
            let cid = format!("628000000{:04}@s.whatsapp.net", i % 20);
            let (mtype, body, fname, fsize) = match i % 5 {
                0 => ("image", format!("Foto proyek #{i}"), None, None),
                1 => (
                    "document",
                    format!("Invoice_{i}.pdf"),
                    Some(format!("Invoice_{i}.pdf")),
                    Some(20_480 + (i % 500) * 1024),
                ),
                2 => (
                    "text",
                    format!("Cek tautan laporan https://example.com/report/{i} sekarang"),
                    None,
                    None,
                ),
                _ => (
                    "text",
                    format!("Diskusi rutin sprint ke-{i} dengan kata kunci target_bench_token"),
                    None,
                    None,
                ),
            };
            sqlx::query(
                "INSERT INTO messages (account_id, message_id, chat_id, direction, msg_type, body, ack, timestamp, is_edited, is_revoked, file_name, file_size, is_view_once)
                 VALUES ('acc-b', ?1, ?2, 'inbound', ?3, ?4, 2, ?5, 0, 0, ?6, ?7, 0)",
            )
            .bind(format!("bm-{i}"))
            .bind(&cid)
            .bind(mtype)
            .bind(&body)
            .bind(1_700_000_000_i64 + i)
            .bind(&fname)
            .bind(fsize)
            .execute(&mut *tx)
            .await
            .unwrap();
        }
        tx.commit().await.unwrap();

        let t0 = std::time::Instant::now();
        let docs = s
            .list_media_hub_items(
                "acc-b",
                None,
                MediaHubTabKind::Documents,
                None,
                MediaHubSort::Newest,
                None,
                60,
            )
            .await
            .unwrap();
        let hub_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(docs.len(), 60);
        assert!(docs
            .iter()
            .all(|d| d.chat_id != "6280000000019@s.whatsapp.net"));

        let t1 = std::time::Instant::now();
        let fts_hits = s
            .search_messages_fts("acc-b", "target_bench_token", true, 50)
            .await
            .unwrap();
        let fts_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(fts_hits.len(), 50);

        assert!(
            hub_ms < 250.0,
            "Media Hub first page query too slow: {hub_ms:.2} ms"
        );
        assert!(fts_ms < 250.0, "FTS5 search query too slow: {fts_ms:.2} ms");
    }

    #[tokio::test]
    async fn f8_08_assistant_migration_0005_crud_and_audit_log() {
        let s = Storage::open_in_memory().await.unwrap();
        let prov = AiProviderRecord {
            id: "prov-1".into(),
            name: "Anthropic".into(),
            kind: "anthropic".into(),
            base_url: "https://api.anthropic.com".into(),
            model: "claude-sonnet-4-6".into(),
            secret_ref: "wahadesk-ai-prov-1".into(),
            supports_tools: true,
            consented_at: Some(1_700_000_000),
            created_at: 1_700_000_000,
        };
        s.upsert_ai_provider(&prov).await.unwrap();
        let list = s.list_ai_providers().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].secret_ref, "wahadesk-ai-prov-1");

        s.upsert_tool_policy("acc-1", "send_message", "off")
            .await
            .unwrap();
        let policies = s.list_tool_policies("acc-1").await.unwrap();
        assert_eq!(
            policies.get("send_message").map(String::as_str),
            Some("off")
        );

        s.append_ai_audit(&AiAuditRecord {
            id: "aud-1".into(),
            account_id: "acc-1".into(),
            session_id: Some("sess-1".into()),
            tool_name: "list_chats".into(),
            args_summary: "{\"limit\":10}".into(),
            decision: "auto".into(),
            outcome: "ok".into(),
            provider_name: "Anthropic".into(),
            created_at: 1_700_000_010,
        })
        .await
        .unwrap();
        assert_eq!(s.list_ai_audit("acc-1", 20).await.unwrap().len(), 1);
        s.clear_ai_audit("acc-1").await.unwrap();
        assert!(s.list_ai_audit("acc-1", 20).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn f10_06_calls_migration_0006_crud_and_order() {
        let s = Storage::open_in_memory().await.unwrap();
        s.upsert_call_record(&CallRecord {
            id: "c-1".into(),
            account_id: "acc-1".into(),
            call_id: "wa-call-01".into(),
            peer_jid: "6280000000101@s.whatsapp.net".into(),
            peer_name: "Joko Contoh".into(),
            direction: "outgoing".into(),
            is_video: false,
            is_group: false,
            started_at: 1_700_000_100,
            duration_s: 258,
            outcome: "completed".into(),
        })
        .await
        .unwrap();
        s.upsert_call_record(&CallRecord {
            id: "c-2".into(),
            account_id: "acc-1".into(),
            call_id: "wa-call-02".into(),
            peer_jid: "6280000000202@s.whatsapp.net".into(),
            peer_name: "Siti Rahmawati".into(),
            direction: "incoming".into(),
            is_video: true,
            is_group: false,
            started_at: 1_700_000_500,
            duration_s: 0,
            outcome: "missed".into(),
        })
        .await
        .unwrap();

        let rows = s.list_calls("acc-1", 20).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].call_id, "wa-call-02");
        assert!(rows[0].is_video);
        assert_eq!(rows[0].outcome, "missed");
        assert_eq!(rows[1].call_id, "wa-call-01");
        assert_eq!(rows[1].duration_s, 258);
    }

    #[tokio::test]
    async fn f11_01_50k_conversation_keyset_and_media_hub_budgets() {
        let s = Storage::open_in_memory().await.unwrap();
        let now = Utc::now();
        s.upsert_instance(&WahaInstance {
            id: "inst-f11".into(),
            name: "Bench50k".into(),
            base_url: "http://127.0.0.1:18765".into(),
            kind: ConnectionKind::Local,
            keyring_entry: "k".into(),
            custom_ca_pem_path: None,
            active: true,
            created_at: now,
        })
        .await
        .unwrap();
        s.upsert_account(&Account {
            id: "acc-f11".into(),
            instance_id: "inst-f11".into(),
            session_name: "default".into(),
            me_id: None,
            display_name: None,
            status: "WORKING".into(),
            engine_name: None,
            read_only: false,
            updated_at: now,
        })
        .await
        .unwrap();

        let cid = "6280000005000@s.whatsapp.net";
        let mut tx = s.pool().begin().await.unwrap();
        sqlx::query(
            "INSERT INTO chats (account_id, chat_id, name, unread_count, last_message_ts, is_archived, is_pinned, is_channel, is_locked)
             VALUES ('acc-f11', ?1, 'Mega Grup 50k', 0, 1700050000, 0, 0, 0, 0)",
        )
        .bind(cid)
        .execute(&mut *tx)
        .await
        .unwrap();

        for i in 0..50_000_i64 {
            let (mtype, body, fname, fsize) = if i % 100 == 0 {
                (
                    "document",
                    format!("Laporan_{i}.pdf"),
                    Some(format!("Laporan_{i}.pdf")),
                    Some(40_960_i64),
                )
            } else if i % 250 == 0 {
                (
                    "text",
                    format!("Ringkasan milestone_f11_target #{i} selesai"),
                    None,
                    None,
                )
            } else {
                ("text", format!("Pesan rutin ke-{i}"), None, None)
            };
            sqlx::query(
                "INSERT INTO messages (account_id, message_id, chat_id, direction, msg_type, body, ack, timestamp, is_edited, is_revoked, file_name, file_size, is_view_once)
                 VALUES ('acc-f11', ?1, ?2, 'inbound', ?3, ?4, 2, ?5, 0, 0, ?6, ?7, 0)",
            )
            .bind(format!("m50k-{i}"))
            .bind(cid)
            .bind(mtype)
            .bind(&body)
            .bind(1_700_000_000_i64 + i)
            .bind(&fname)
            .bind(fsize)
            .execute(&mut *tx)
            .await
            .unwrap();
        }
        tx.commit().await.unwrap();

        // §3.7 Budget 1: 50,000-message conversation keyset first-page < 150ms
        let t_conv = std::time::Instant::now();
        let page = s
            .list_messages_before("acc-f11", cid, 1_700_060_000, 80)
            .await
            .unwrap();
        let conv_ms = t_conv.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(page.len(), 80);

        // §3.7 Budget 2: Global Media Hub first page
        let t_hub = std::time::Instant::now();
        let docs = s
            .list_media_hub_items(
                "acc-f11",
                None,
                MediaHubTabKind::Documents,
                None,
                MediaHubSort::Newest,
                None,
                60,
            )
            .await
            .unwrap();
        let hub_ms = t_hub.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(docs.len(), 60);

        // §3.7 Budget 3: FTS5 search
        let t_fts = std::time::Instant::now();
        let hits = s
            .search_messages_fts("acc-f11", "milestone_f11_target", true, 50)
            .await
            .unwrap();
        let fts_ms = t_fts.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(hits.len(), 50);

        println!(
            "BENCH_F11_50K: keyset_first_page={conv_ms:.2}ms media_hub_first_page={hub_ms:.2}ms fts5_search={fts_ms:.2}ms"
        );
        assert!(
            conv_ms < 150.0,
            "50k conversation keyset exceeded 150ms: {conv_ms:.2}ms"
        );
        assert!(
            hub_ms < 150.0,
            "Media Hub first page too slow: {hub_ms:.2}ms"
        );
        assert!(fts_ms < 150.0, "FTS5 search too slow: {fts_ms:.2}ms");
    }

    #[tokio::test]
    async fn f11_03_open_with_key_hook_rejects_malformed_hex_and_opens_valid() {
        let dir = std::env::temp_dir().join(format!("wahadesk_f11_key_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("enc.db");

        assert!(Storage::open_with_key_hook(&db_path, Some("not-hex"))
            .await
            .is_err());
        let valid_hex = "a".repeat(64);
        let s = Storage::open_with_key_hook(&db_path, Some(&valid_hex))
            .await
            .unwrap();
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn lid_chat_merges_into_pn_and_digit_name_heals() {
        // Synthetic identities only.
        let storage = Storage::open_in_memory().await.unwrap();
        storage.upsert_instance(&sample_instance("inst-1")).await.unwrap();
        storage
            .upsert_account(&sample_account("acc-1", "inst-1", None))
            .await
            .unwrap();
        let lid = "621234567890123@lid";
        let pn = "6281234567890@s.whatsapp.net";
        // Legacy LID chat with digit name + a message under the LID id.
        storage
            .upsert_chat(&Chat {
                account_id: "acc-1".into(),
                chat_id: lid.into(),
                name: "621234567890123".into(),
                unread_count: 2,
                last_message_ts: Some(100),
                ..Default::default()
            })
            .await
            .unwrap();
        storage
            .upsert_message(&Message {
                account_id: "acc-1".into(),
                message_id: "m-lid".into(),
                chat_id: lid.into(),
                direction: MessageDirection::Inbound,
                msg_type: "text".into(),
                body: "halo".into(),
                timestamp: 100,
                sender_jid: Some(lid.into()),
                sender_name: Some("621234567890123".into()),
                sender_phone: Some("+621234567890123".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        // Canonical PN overview row carrying the LID alternate + saved name.
        storage
            .upsert_chat(&Chat {
                account_id: "acc-1".into(),
                chat_id: pn.into(),
                name: "Joko Contoh".into(),
                unread_count: 1,
                last_message_ts: Some(110),
                phone: Some("+62 812-3456-7890".into()),
                lid: Some(lid.into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let chats = storage.list_chats("acc-1", 50, 0).await.unwrap();
        assert_eq!(chats.len(), 1, "LID duplicate must merge: {chats:?}");
        assert_eq!(chats[0].chat_id, pn);
        assert_eq!(chats[0].name, "Joko Contoh");
        assert_eq!(chats[0].phone.as_deref(), Some("+62 812-3456-7890"));
        let msgs = storage.list_messages("acc-1", pn, 50, 0).await.unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].sender_jid.as_deref(), Some(pn));
        // LID-fabricated phone dropped at upsert time.
        assert_eq!(msgs[0].sender_phone, None);

        // Placeholder overview name must not clobber the saved name.
        storage
            .upsert_chat(&Chat {
                account_id: "acc-1".into(),
                chat_id: pn.into(),
                name: "+62 812-3456-7890".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        let chats = storage.list_chats("acc-1", 50, 0).await.unwrap();
        assert_eq!(chats[0].name, "Joko Contoh");

        // Healed sender name replaces frozen digit name on re-upsert.
        storage
            .upsert_message(&Message {
                account_id: "acc-1".into(),
                message_id: "m-lid".into(),
                chat_id: pn.into(),
                direction: MessageDirection::Inbound,
                msg_type: "text".into(),
                body: "halo".into(),
                timestamp: 100,
                sender_jid: Some(pn.into()),
                sender_name: Some("Joko Contoh".into()),
                sender_phone: Some("+62 812-3456-7890".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let msgs = storage.list_messages("acc-1", pn, 50, 0).await.unwrap();
        assert_eq!(msgs[0].sender_name.as_deref(), Some("Joko Contoh"));
        assert_eq!(msgs[0].sender_phone.as_deref(), Some("+62 812-3456-7890"));
    }

    #[tokio::test]
    async fn community_tree_persists_and_flows_relation_to_chats() {
        let storage = Storage::open_in_memory().await.unwrap();
        storage
            .upsert_instance(&sample_instance("inst-1"))
            .await
            .unwrap();
        storage
            .upsert_account(&sample_account("acc-1", "inst-1", None))
            .await
            .unwrap();
        let comm = CommunitySummary {
            jid: "120363000000000101@g.us".into(),
            name: "Komunitas A".into(),
            description: String::new(),
            announcement_jid: Some("120363000000000102@g.us".into()),
            announcement_name: Some("Pengumuman A".into()),
            announcement_joined: true,
            joined_subgroups: vec!["120363000000000103@g.us".into()],
            joined_subgroup_details: vec![GroupMetadata {
                chat_id: "120363000000000103@g.us".into(),
                name: "Subgrup Tanpa Percakapan".into(),
                community_jid: Some("120363000000000101@g.us".into()),
                community_name: Some("Komunitas A".into()),
                ..Default::default()
            }],
            joinable_subgroups: vec![GroupMetadata {
                chat_id: "120363000000000104@g.us".into(),
                name: "Subgrup Bisa Diikuti".into(),
                ..Default::default()
            }],
            error: None,
        };
        storage
            .replace_communities("acc-1", std::slice::from_ref(&comm))
            .await
            .unwrap();
        let loaded = storage.list_communities("acc-1").await.unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].announcement_name.as_deref(), Some("Pengumuman A"));
        assert_eq!(
            loaded[0].joined_subgroup_details[0].name,
            "Subgrup Tanpa Percakapan"
        );
        assert_eq!(loaded[0].joinable_subgroups[0].name, "Subgrup Bisa Diikuti");
        // Relasi mengalir ke chats walau belum ada percakapan; joinable bukan chat.
        let sub = storage
            .get_chat("acc-1", "120363000000000103@g.us")
            .await
            .unwrap()
            .expect("subgroup chat row");
        assert_eq!(
            sub.community_jid.as_deref(),
            Some("120363000000000101@g.us")
        );
        assert_eq!(sub.community_name.as_deref(), Some("Komunitas A"));
        let ann = storage
            .get_chat("acc-1", "120363000000000102@g.us")
            .await
            .unwrap()
            .expect("announcement chat row");
        assert!(ann.is_announcement);
        assert!(storage
            .get_chat("acc-1", "120363000000000104@g.us")
            .await
            .unwrap()
            .is_none());
        // Pohon kosong otoritatif membersihkan relasi basi.
        storage.replace_communities("acc-1", &[]).await.unwrap();
        assert!(storage.list_communities("acc-1").await.unwrap().is_empty());
        let sub = storage
            .get_chat("acc-1", "120363000000000103@g.us")
            .await
            .unwrap()
            .expect("chat row remains");
        assert!(sub.community_jid.is_none());
    }

    #[tokio::test]
    async fn upsert_chat_synced_flags_can_go_down_local_flags_stay() {
        // Issue 3: unarchive/unpin/unmute/leave-channel dari HP harus
        // tercermin; favorit/kunci lokal tidak boleh terhapus sync.
        let storage = Storage::open_in_memory().await.unwrap();
        storage
            .upsert_instance(&sample_instance("inst-1"))
            .await
            .unwrap();
        storage
            .upsert_account(&sample_account("acc-1", "inst-1", None))
            .await
            .unwrap();
        let base = Chat {
            account_id: "acc-1".into(),
            chat_id: "120363000000000001@newsletter".into(),
            name: "Saluran Uji".into(),
            is_archived: true,
            is_pinned: true,
            is_channel: true,
            is_favorite: true,
            muted_until: Some(-1),
            is_locked: true,
            ..Default::default()
        };
        storage.upsert_chat(&base).await.unwrap();
        let cleared = Chat {
            is_archived: false,
            is_pinned: false,
            is_channel: false,
            is_favorite: false,
            muted_until: None,
            is_locked: false,
            ..base.clone()
        };
        storage.upsert_chat(&cleared).await.unwrap();
        let got = storage
            .get_chat("acc-1", "120363000000000001@newsletter")
            .await
            .unwrap()
            .unwrap();
        assert!(!got.is_archived, "unarchive harus tercermin");
        assert!(!got.is_pinned, "unpin harus tercermin");
        assert!(!got.is_channel, "leave channel harus tercermin");
        assert_eq!(got.muted_until, None, "unmute harus tercermin");
        assert!(got.is_favorite, "favorit lokal dipertahankan");
        assert!(got.is_locked, "kunci lokal dipertahankan");
    }

    #[tokio::test]
    async fn list_chats_filtered_finds_archived_and_channel_beyond_top_200() {
        // Issue 3: arsip/channel lama (ts kecil/0) terdorong keluar
        // jendela 200 teratas; query per bendera harus menemukannya.
        let storage = Storage::open_in_memory().await.unwrap();
        storage
            .upsert_instance(&sample_instance("inst-1"))
            .await
            .unwrap();
        storage
            .upsert_account(&sample_account("acc-1", "inst-1", None))
            .await
            .unwrap();
        for i in 0..210 {
            storage
                .upsert_chat(&Chat {
                    account_id: "acc-1".into(),
                    chat_id: format!("6280000000{i:03}@s.whatsapp.net"),
                    name: format!("Kontak {i}"),
                    last_message_ts: Some(10_000 + i),
                    ..Default::default()
                })
                .await
                .unwrap();
        }
        storage
            .upsert_chat(&Chat {
                account_id: "acc-1".into(),
                chat_id: "6280000000999@s.whatsapp.net".into(),
                name: "Arsip Lama".into(),
                last_message_ts: Some(1),
                is_archived: true,
                ..Default::default()
            })
            .await
            .unwrap();
        storage
            .upsert_chat(&Chat {
                account_id: "acc-1".into(),
                chat_id: "120363000000000002@newsletter".into(),
                name: "Channel Sepi".into(),
                last_message_ts: Some(0),
                is_channel: true,
                ..Default::default()
            })
            .await
            .unwrap();

        let top = storage.list_chats("acc-1", 200, 0).await.unwrap();
        assert_eq!(top.len(), 200);
        assert!(top.iter().all(|c| !c.is_archived && !c.is_channel));

        let archived = storage
            .list_chats_filtered("acc-1", ChatListFilter::Archived, 200, 0)
            .await
            .unwrap();
        assert_eq!(archived.len(), 1);
        assert_eq!(archived[0].name, "Arsip Lama");

        let channels = storage
            .list_chats_filtered("acc-1", ChatListFilter::Channels, 200, 0)
            .await
            .unwrap();
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].name, "Channel Sepi");
    }
    #[tokio::test]
    async fn pagination_beyond_200_chats_and_50_messages() {
        let storage = Storage::open_in_memory().await.unwrap();
        storage.upsert_instance(&sample_instance("inst-1")).await.unwrap();
        storage
            .upsert_account(&sample_account("acc-1", "inst-1", None))
            .await
            .unwrap();
        for i in 0..250 {
            storage
                .upsert_chat(&Chat {
                    account_id: "acc-1".into(),
                    chat_id: format!("6281000000{i:03}@s.whatsapp.net"),
                    name: format!("Sintetis {i}"),
                    last_message_ts: Some(20_000 + i),
                    ..Default::default()
                })
                .await
                .unwrap();
        }
        assert_eq!(storage.count_chats("acc-1").await.unwrap(), 250);
        let page1 = storage.list_chats("acc-1", 200, 0).await.unwrap();
        let page2 = storage.list_chats("acc-1", 200, 200).await.unwrap();
        assert_eq!(page1.len(), 200);
        assert_eq!(page2.len(), 50);
        assert!(page2
            .iter()
            .all(|c| page1.iter().all(|p| p.chat_id != c.chat_id)));

        let chat_id = "6281000000001@s.whatsapp.net";
        for i in 0..120 {
            storage
                .upsert_message(&Message {
                    account_id: "acc-1".into(),
                    message_id: format!("msg-{i:03}"),
                    chat_id: chat_id.into(),
                    direction: MessageDirection::Inbound,
                    msg_type: "text".into(),
                    body: format!("sintetis riwayat {i}"),
                    ack: 1,
                    timestamp: 30_000 + i,
                    ..Default::default()
                })
                .await
                .unwrap();
        }
        assert_eq!(storage.count_messages("acc-1", chat_id).await.unwrap(), 120);
        let newest = storage.list_messages("acc-1", chat_id, 50, 0).await.unwrap();
        assert_eq!(newest.len(), 50);
        let oldest = &newest[0];
        let older = storage
            .list_messages_before_cursor(
                "acc-1",
                chat_id,
                oldest.timestamp,
                &oldest.message_id,
                50,
            )
            .await
            .unwrap();
        assert_eq!(older.len(), 50);
        assert!(older
            .iter()
            .all(|m| newest.iter().all(|n| n.message_id != m.message_id)));
        let oldest2 = &older[0];
        let oldest_page = storage
            .list_messages_before_cursor(
                "acc-1",
                chat_id,
                oldest2.timestamp,
                &oldest2.message_id,
                50,
            )
            .await
            .unwrap();
        assert_eq!(oldest_page.len(), 20);

        // Pencarian menjangkau riwayat lama yang sudah termuat.
        let (hits, total) = storage
            .search_messages_with_total("acc-1", "sintetis riwayat 3", 50)
            .await
            .unwrap();
        assert!(total >= 1 && hits.iter().any(|m| m.message_id == "msg-003"));
        let (hits, total) = storage
            .search_messages_with_total("acc-1", "sintetis riwayat", 50)
            .await
            .unwrap();
        assert_eq!(hits.len(), 50);
        assert_eq!(total, 120);
    }

}
