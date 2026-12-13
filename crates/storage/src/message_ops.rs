//! Operasi pesan terarah: edit, tarik (revoke), semat, dedupe event aksi.
use super::{Storage, StorageError};
use wahadesk_core::Message;

impl Storage {
    pub async fn get_message(
        &self,
        account_id: &str,
        message_id: &str,
    ) -> Result<Option<Message>, StorageError> {
        let row = sqlx::query(
            "SELECT account_id, message_id, chat_id, direction, msg_type, body, media_ref, ack, timestamp, is_edited, is_revoked, sender_jid, sender_name, sender_phone, quoted_id, quoted_sender, quoted_body, reaction, is_starred, file_name, file_size, mime_type, duration_s, is_view_once, expires_at, is_forwarded, forwarding_score, pinned_until FROM messages WHERE account_id = ?1 AND message_id = ?2",
        )
        .bind(account_id)
        .bind(message_id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(Self::row_to_message).transpose()
    }

    /// Edit terarah: hanya pesan yang belum ditarik.
    pub async fn apply_message_edit(
        &self,
        account_id: &str,
        message_id: &str,
        new_body: &str,
    ) -> Result<bool, StorageError> {
        let n = sqlx::query(
            "UPDATE messages SET body = ?3, is_edited = 1 WHERE account_id = ?1 AND message_id = ?2 AND is_revoked = 0",
        )
        .bind(account_id)
        .bind(message_id)
        .bind(new_body)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(n > 0)
    }

    /// Tarik pesan: pertahankan baris/bubble, tandai revoked.
    pub async fn apply_message_revoke(
        &self,
        account_id: &str,
        message_id: &str,
    ) -> Result<bool, StorageError> {
        let n = sqlx::query(
            "UPDATE messages SET is_revoked = 1 WHERE account_id = ?1 AND message_id = ?2",
        )
        .bind(account_id)
        .bind(message_id)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(n > 0)
    }

    pub async fn set_message_pinned(
        &self,
        account_id: &str,
        message_id: &str,
        pinned_until: Option<i64>,
    ) -> Result<bool, StorageError> {
        let n = sqlx::query(
            "UPDATE messages SET pinned_until = ?3 WHERE account_id = ?1 AND message_id = ?2",
        )
        .bind(account_id)
        .bind(message_id)
        .bind(pinned_until)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(n > 0)
    }

    pub async fn count_pinned_messages(
        &self,
        account_id: &str,
        chat_id: &str,
        now_ts: i64,
    ) -> Result<i64, StorageError> {
        let n: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM messages WHERE account_id = ?1 AND chat_id = ?2 AND pinned_until IS NOT NULL AND pinned_until > ?3",
        )
        .bind(account_id)
        .bind(chat_id)
        .bind(now_ts)
        .fetch_one(&self.pool)
        .await?;
        Ok(n)
    }

    /// Dedupe event mutasi berdasarkan id aksi (bukan id pesan asli).
    /// true = pertama kali, false = duplikat.
    pub async fn mark_event_seen(
        &self,
        account_id: &str,
        event_id: &str,
        seen_at_ts: i64,
    ) -> Result<bool, StorageError> {
        let n = sqlx::query(
            "INSERT OR IGNORE INTO seen_events (account_id, event_id, seen_at) VALUES (?1, ?2, ?3)",
        )
        .bind(account_id)
        .bind(event_id)
        .bind(seen_at_ts)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(n > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wahadesk_core::MessageDirection;

    fn msg(id: &str, body: &str) -> Message {
        Message {
            account_id: "acc-1".into(),
            message_id: id.into(),
            chat_id: "6281@s.whatsapp.net".into(),
            direction: MessageDirection::Outbound,
            msg_type: "text".into(),
            body: body.into(),
            timestamp: 100,
            is_forwarded: true,
            forwarding_score: 2,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn edit_revoke_pin_and_backfill_does_not_resurrect() {
        let storage = Storage::open_in_memory().await.unwrap();
        sqlx::query("INSERT INTO waha_instances (id,name,base_url,kind,keyring_entry,created_at) VALUES ('inst-1','t','http://127.0.0.1','local','k','2026-01-01')")
            .execute(&storage.pool).await.unwrap();
        sqlx::query("INSERT INTO accounts (id,instance_id,session_name,status,updated_at) VALUES ('acc-1','inst-1','default','WORKING','2026-01-01')")
            .execute(&storage.pool).await.unwrap();
        storage.upsert_message(&msg("m1", "halo")).await.unwrap();
        let got = storage.get_message("acc-1", "m1").await.unwrap().unwrap();
        assert!(got.is_forwarded && got.forwarding_score == 2);

        assert!(storage.apply_message_edit("acc-1", "m1", "halo baru").await.unwrap());
        let got = storage.get_message("acc-1", "m1").await.unwrap().unwrap();
        assert_eq!(got.body, "halo baru");
        assert!(got.is_edited);

        assert!(storage.set_message_pinned("acc-1", "m1", Some(9_999)).await.unwrap());
        assert_eq!(storage.count_pinned_messages("acc-1", "6281@s.whatsapp.net", 100).await.unwrap(), 1);
        assert!(storage.set_message_pinned("acc-1", "m1", None).await.unwrap());
        assert_eq!(storage.count_pinned_messages("acc-1", "6281@s.whatsapp.net", 100).await.unwrap(), 0);

        assert!(storage.apply_message_revoke("acc-1", "m1").await.unwrap());
        // Edit setelah ditarik ditolak; backfill isi lama tidak menghidupkan.
        assert!(!storage.apply_message_edit("acc-1", "m1", "bangkit").await.unwrap());
        storage.upsert_message(&msg("m1", "halo")).await.unwrap();
        let got = storage.get_message("acc-1", "m1").await.unwrap().unwrap();
        assert!(got.is_revoked);
        assert_eq!(got.body, "halo baru", "body revoked dipertahankan, bukan backfill");

        assert!(storage.mark_event_seen("acc-1", "aksi-1", 1).await.unwrap());
        assert!(!storage.mark_event_seen("acc-1", "aksi-1", 2).await.unwrap());
    }
}
