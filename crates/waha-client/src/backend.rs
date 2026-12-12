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
                return Err("Info grup detail tidak tersedia di mode WAHA Remote".into());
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
                return Ok(Vec::new());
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
            if self.caps.remote_waha {
                return Err("Keluar dari grup tidak didukung di mode WAHA Remote".into());
            }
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
            // WAHA Remote: arsip punya endpoint resmi, pin/mute chat
            // tidak ada -> Ok(false) = hanya lokal, banner harus jujur.
            if self.caps.archive_remote {
                if let ChatAppStateMutation::Archive { archived } = mutation {
                    return self
                        .client
                        .set_chat_archived_remote(session, chat_jid, archived)
                        .await
                        .map(|()| true)
                        .map_err(|e| e.to_string());
                }
                return Ok(false);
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

        // Safe fallback: no network request issued, returns Ok(false) / empty Vec / friendly Err
        assert!(!backend
            .sync_chat_state(
                "default",
                "6280000000001@s.whatsapp.net",
                ChatAppStateMutation::Pin { pinned: true }
            )
            .await
            .unwrap());
        assert!(backend
            .fetch_communities("default")
            .await
            .unwrap()
            .is_empty());
        assert!(backend
            .fetch_group_info("default", "120363000000000001@g.us")
            .await
            .is_err());
    }
}
