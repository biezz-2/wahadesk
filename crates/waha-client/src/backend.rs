use crate::client::WahaClient;
use wahadesk_core::{
    BlockedContact, BoxFuture, ChatAppStateMutation, CommunitySummary, CreatedChannel,
    EngineBackend, EngineCapabilities, GroupMetadata, GroupSettingsUpdate, StatusPostPayload,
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

    fn set_contact_blocked<'a>(
        &'a self,
        session: &'a str,
        contact_jid: &'a str,
        blocked: bool,
    ) -> BoxFuture<'a, Result<Vec<BlockedContact>, String>> {
        Box::pin(async move {
            if !self.caps.block_contact {
                return Err("Blokir kontak tidak didukung pada engine ini".into());
            }
            self.client
                .set_contact_blocked(session, contact_jid, blocked)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn list_blocked_contacts<'a>(
        &'a self,
        session: &'a str,
    ) -> BoxFuture<'a, Result<Vec<BlockedContact>, String>> {
        Box::pin(async move {
            if !self.caps.blocked_list {
                return Err("Daftar terblokir tidak didukung pada engine ini".into());
            }
            self.client
                .list_blocked_contacts(session)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn create_group<'a>(
        &'a self,
        session: &'a str,
        name: &'a str,
        participants: &'a [String],
        description: &'a str,
        community_jid: Option<&'a str>,
    ) -> BoxFuture<'a, Result<GroupMetadata, String>> {
        Box::pin(async move {
            if !self.caps.create_group {
                return Err("Membuat grup tidak didukung pada engine ini".into());
            }
            self.client
                .create_group(session, name, participants, description, community_jid)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn create_community<'a>(
        &'a self,
        session: &'a str,
        name: &'a str,
        description: &'a str,
    ) -> BoxFuture<'a, Result<GroupMetadata, String>> {
        Box::pin(async move {
            if !self.caps.create_community {
                return Err("Membuat komunitas tidak didukung pada engine ini".into());
            }
            self.client
                .create_community(session, name, description)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn create_channel<'a>(
        &'a self,
        session: &'a str,
        name: &'a str,
        description: &'a str,
    ) -> BoxFuture<'a, Result<CreatedChannel, String>> {
        Box::pin(async move {
            if !self.caps.create_channel {
                return Err("Membuat saluran tidak didukung pada engine ini".into());
            }
            self.client
                .create_channel(session, name, description)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn group_invite_info<'a>(
        &'a self,
        session: &'a str,
        code: &'a str,
    ) -> BoxFuture<'a, Result<GroupMetadata, String>> {
        Box::pin(async move {
            if !self.caps.join_group_link {
                return Err("Pratinjau undangan grup tidak didukung pada engine ini".into());
            }
            self.client
                .group_invite_info(session, code)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn join_group_with_link<'a>(
        &'a self,
        session: &'a str,
        code: &'a str,
    ) -> BoxFuture<'a, Result<GroupMetadata, String>> {
        Box::pin(async move {
            if !self.caps.join_group_link {
                return Err("Gabung grup via tautan tidak didukung pada engine ini".into());
            }
            self.client
                .join_group_with_link(session, code)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn update_group_participants<'a>(
        &'a self,
        session: &'a str,
        group_jid: &'a str,
        action: &'a str,
        participants: &'a [String],
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if !self.caps.group_admin {
                return Err("Admin grup tidak didukung pada engine ini".into());
            }
            self.client
                .update_group_participants(session, group_jid, action, participants)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn update_group_settings<'a>(
        &'a self,
        session: &'a str,
        group_jid: &'a str,
        settings: &'a GroupSettingsUpdate,
    ) -> BoxFuture<'a, Result<GroupMetadata, String>> {
        Box::pin(async move {
            if !self.caps.group_admin {
                return Err("Admin grup tidak didukung pada engine ini".into());
            }
            self.client
                .update_group_settings(session, group_jid, settings)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn group_invite_link<'a>(
        &'a self,
        session: &'a str,
        group_jid: &'a str,
        reset: bool,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            if !self.caps.group_admin {
                return Err("Admin grup tidak didukung pada engine ini".into());
            }
            self.client
                .group_invite_link(session, group_jid, reset)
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
