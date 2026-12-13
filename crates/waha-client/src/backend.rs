use crate::client::WahaClient;
use wahadesk_core::{
    BoxFuture, ChatAppStateMutation, CommunitySummary, EngineBackend, EngineCapabilities,
    GroupMetadata, StatusPostPayload,
};

/// `EngineBackend` adapter over `WahaClient` supporting both embedded Go (`whatsmeow`)
/// and external WAHA Remote with automatic safe fallbacks (`F2-05`).
#[derive(Debug, Clone)]
pub struct WahaEngineBackend {
    client: WahaClient,
    caps: EngineCapabilities,
}

impl WahaEngineBackend {
    pub fn new(client: WahaClient, caps: EngineCapabilities) -> Self {
        Self { client, caps }
    }

    pub fn client(&self) -> &WahaClient {
        &self.client
    }
}

impl EngineBackend for WahaEngineBackend {
    fn capabilities(&self) -> EngineCapabilities {
        self.caps.clone()
    }

    fn fetch_group_info<'a>(
        &'a self,
        session: &'a str,
        group_jid: &'a str,
    ) -> BoxFuture<'a, Result<GroupMetadata, String>> {
        Box::pin(async move {
            if !self.caps.group_info {
                return Err("Info grup detail tidak tersedia di backend ini".into());
            }
            self.client
                .get_group_info(session, group_jid)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn fetch_communities<'a>(
        &'a self,
        session: &'a str,
    ) -> BoxFuture<'a, Result<Vec<CommunitySummary>, String>> {
        Box::pin(async move {
            if !self.caps.communities {
                // Jujur, bukan daftar kosong palsu: WAHA resmi tidak
                // punya API komunitas.
                return Err(
                    "Komunitas tidak tersedia di WAHA Remote (tidak ada API komunitas resmi)"
                        .into(),
                );
            }
            self.client
                .list_communities(session)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn leave_group<'a>(
        &'a self,
        session: &'a str,
        group_jid: &'a str,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            // Keluar grup didukung kedua backend:
            // POST /api/{session}/groups/{groupId}/leave.
            self.client
                .leave_group(session, group_jid)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn post_status<'a>(
        &'a self,
        session: &'a str,
        payload: StatusPostPayload,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            if !self.caps.status_post {
                return Err("Posting status tidak didukung pada engine ini".into());
            }
            self.client
                .post_status(session, &payload)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn sync_chat_state<'a>(
        &'a self,
        session: &'a str,
        chat_jid: &'a str,
        mutation: ChatAppStateMutation,
    ) -> BoxFuture<'a, Result<bool, String>> {
        Box::pin(async move {
            // WAHA resmi: client memetakan archive/star/mark-read ke
            // endpoint resmi; pin/mute/favorite/lock -> Ok(false)
            // lokal saja. Archive/star yang engine-nya tidak mendukung
            // (GOWS) juga Ok(false), bukan tembakan 404/422.
            if self.caps.remote_waha {
                match &mutation {
                    ChatAppStateMutation::Archive { .. } if !self.caps.archive_remote => {
                        return Ok(false);
                    }
                    ChatAppStateMutation::StarMessage { .. } if !self.caps.star_sync => {
                        return Ok(false);
                    }
                    _ => {}
                }
                return self
                    .client
                    .sync_chat_state(session, chat_jid, &mutation)
                    .await
                    .map_err(|e| e.to_string());
            }
            if !self.caps.appstate_sync {
                return Ok(false);
            }
            self.client
                .sync_chat_state(session, chat_jid, &mutation)
                .await
                .map_err(|e| e.to_string())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wahadesk_core::ConnectionKind;

    #[tokio::test]
    async fn remote_waha_fallback_safely_disables_unsupported_endpoints() {
        let client = WahaClient::new(
            "https://waha.example.com",
            ConnectionKind::Remote,
            "test-key".into(),
            None,
        )
        .unwrap();
        let backend = WahaEngineBackend::new(client, EngineCapabilities::remote_waha_fallback());
        assert!(backend.capabilities().remote_waha);
        assert!(!backend.capabilities().appstate_sync);
        assert!(!backend.capabilities().supports_any_calls());

        // Capability remote hasil fallback semua-engine: grup/status
        // didukung resmi, komunitas/appstate tidak.
        assert!(backend.capabilities().group_info);
        assert!(backend.capabilities().status_post);
        assert!(!backend.capabilities().communities);
        assert!(!backend.capabilities().status_list);
        // Safe fallback: no network request issued, returns Ok(false) / friendly Err
        assert!(!backend
            .sync_chat_state(
                "default",
                "6280000000001@s.whatsapp.net",
                ChatAppStateMutation::Pin { pinned: true }
            )
            .await
            .unwrap());
        assert!(backend.fetch_communities("default").await.is_err());
    }
}
