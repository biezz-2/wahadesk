use crate::embedded_engine::{EmbeddedEngine, EMBEDDED_ACCOUNT_ID, EMBEDDED_INSTANCE_ID};
use chrono::Utc;
use eframe::egui;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc as std_mpsc;
use std::time::Duration;
use tokio::sync::mpsc as tokio_mpsc;
use uuid::Uuid;
use wahadesk_core::{
    validate_endpoint_url, Account, Chat, ConnectionKind, ConnectionTestResult, Message,
    MessageDirection, OutboundRateLimiter, SecurityEvent, SessionInfo, SyncCursor, WahaInstance,
};
use wahadesk_storage::{Storage, DEFAULT_RETENTION_DAYS};
use wahadesk_waha_client::{
    spawn_ws_listener, KeyringStore, MessageDto, SendOutcome, WahaClient, WsAuthMode,
    WsClientEvent, WsConfig, WsEnvelopeDto,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsConnectionState {
    Disconnected,
    Connected,
    Reconnecting { attempt: u32, backoff_secs: u64 },
}

#[derive(Debug)]
pub enum AppCommand {
    Bootstrap,
    TestConnection {
        base_url: String,
        kind: ConnectionKind,
        api_key: String,
        custom_ca_pem_path: Option<String>,
    },
    SaveInstance {
        name: String,
        base_url: String,
        kind: ConnectionKind,
        api_key: String,
        custom_ca_pem_path: Option<String>,
    },
    RefreshSessions {
        instance_id: String,
        include_stopped: bool,
    },
    ConnectWebSocket {
        instance_id: String,
        auth_mode: WsAuthMode,
    },
    DisconnectWebSocket {
        instance_id: String,
    },
    FetchQr {
        instance_id: String,
        session_name: String,
    },
    SelectAccount {
        account_id: String,
    },
    SelectChat {
        account_id: String,
        chat_id: String,
    },
    StartNewChat {
        account_id: String,
        phone_or_jid: String,
    },
    SendMessage {
        account_id: String,
        chat_id: String,
        text: String,
    },
    SearchLocal {
        account_id: String,
        query: String,
    },
    WipeAccount {
        account_id: String,
    },
    WipeInstance {
        instance_id: String,
    },
    UpdateRetentionDays(i64),
    LoadSecurityEvents,
}

#[derive(Debug)]
#[allow(dead_code)]
pub enum AppEvent {
    LoadedState {
        instances: Vec<WahaInstance>,
        accounts: Vec<Account>,
        retention_days: i64,
        auto_select_account: Option<String>,
    },
    ConnectionTested(ConnectionTestResult),
    InstanceSaved(WahaInstance),
    SessionsRefreshed {
        instance_id: String,
        sessions: Vec<SessionInfo>,
        accounts: Vec<Account>,
    },
    QrLoaded {
        session_name: String,
        qr_raw: String,
    },
    QrCleared,
    ChatsLoaded {
        account_id: String,
        chats: Vec<Chat>,
        from_cache: bool,
    },
    MessagesLoaded {
        account_id: String,
        chat_id: String,
        messages: Vec<Message>,
        from_cache: bool,
    },
    IncomingMessage {
        account_id: String,
        chat_id: String,
        message: Message,
    },
    SessionStatusUpdated {
        account_id: String,
        status: String,
    },
    WsStatusChanged {
        instance_id: String,
        state: WsConnectionState,
    },
    SendResult {
        chat_id: String,
        outcome: Result<SendOutcome, String>,
    },
    SearchResults(Vec<Message>),
    AccountWiped {
        account_id: String,
        guidance: String,
    },
    InstanceWiped {
        instance_id: String,
        guidance: String,
    },
    SecurityEventsLoaded(Vec<SecurityEvent>),
    StatusNotice(String),
    Error(String),
}

pub struct WorkerHandle {
    pub cmd_tx: tokio_mpsc::UnboundedSender<AppCommand>,
    pub evt_rx: std_mpsc::Receiver<AppEvent>,
}

struct ActiveWs {
    listener_handle: tokio::task::JoinHandle<()>,
    forwarder_handle: tokio::task::JoinHandle<()>,
    was_reconnecting: bool,
}

impl ActiveWs {
    fn abort(self) {
        self.forwarder_handle.abort();
        self.listener_handle.abort();
    }
}

/// Spawns the background Tokio worker so zero I/O or keyring calls happen on the render thread (A4, NFR-01).
/// Uses event-driven `ctx.request_repaint()` instead of fixed timers (A10, NFR-02).
pub fn spawn_worker(ctx: egui::Context, db_path: PathBuf) -> WorkerHandle {
    let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<AppCommand>();
    let (evt_tx, evt_rx) = std_mpsc::channel::<AppEvent>();

    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("gagal membuat Tokio runtime");

        rt.block_on(async move {
            let emit = |ev: AppEvent| {
                let _ = evt_tx.send(ev);
                ctx.request_repaint();
            };

            let data_dir = db_path
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."));

            let storage = match Storage::open(&db_path).await {
                Ok(s) => s,
                Err(e) => {
                    emit(AppEvent::Error(format!("Gagal membuka cache SQLite: {e}")));
                    return;
                }
            };

            let keyring = KeyringStore::new();
            let mut rate_limiter = OutboundRateLimiter::default();
            let mut embedded_engine: Option<EmbeddedEngine> = None;
            let mut embedded_api_key: Option<String> = None;

            let (ws_in_tx, mut ws_in_rx) =
                tokio_mpsc::channel::<(String, WsClientEvent)>(1_000);
            let mut active_ws: HashMap<String, ActiveWs> = HashMap::new();
            let mut active_account_id: Option<String> = None;
            let mut active_chat_id: Option<String> = None;

            loop {
                tokio::select! {
                    Some((inst_id, ws_ev)) = ws_in_rx.recv() => {
                        match ws_ev {
                            WsClientEvent::Connected => {
                                let needs_backfill = active_ws
                                    .get_mut(&inst_id)
                                    .map(|entry| {
                                        let was = entry.was_reconnecting;
                                        entry.was_reconnecting = false;
                                        was
                                    })
                                    .unwrap_or(false);

                                emit(AppEvent::WsStatusChanged {
                                    instance_id: inst_id.clone(),
                                    state: WsConnectionState::Connected,
                                });

                                if needs_backfill {
                                    if let (Some(acc_id), Some(chat_id)) =
                                        (active_account_id.clone(), active_chat_id.clone())
                                    {
                                        backfill_chat(
                                            &storage,
                                            &keyring,
                                            embedded_api_key.as_deref(),
                                            &acc_id,
                                            &chat_id,
                                            &emit,
                                        )
                                        .await;
                                    }
                                }
                            }
                            WsClientEvent::Reconnecting { attempt, backoff_secs } => {
                                if let Some(entry) = active_ws.get_mut(&inst_id) {
                                    entry.was_reconnecting = true;
                                }
                                emit(AppEvent::WsStatusChanged {
                                    instance_id: inst_id,
                                    state: WsConnectionState::Reconnecting { attempt, backoff_secs },
                                });
                            }
                            WsClientEvent::Disconnected(reason) => {
                                if let Some(old) = active_ws.remove(&inst_id) {
                                    old.abort();
                                }
                                emit(AppEvent::WsStatusChanged {
                                    instance_id: inst_id,
                                    state: WsConnectionState::Disconnected,
                                });
                                emit(AppEvent::Error(format!("WebSocket terputus: {reason}")));
                            }
                            WsClientEvent::WahaEvent(env) => {
                                let ev_kind = env.event.clone();
                                let new_status = env
                                    .payload
                                    .get("status")
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string());
                                let session_name = env
                                    .session
                                    .clone()
                                    .unwrap_or_else(|| "default".to_string());

                                handle_waha_ws_event(&storage, &inst_id, env, &emit).await;

                                // Auto-fetch visual QR when engine enters SCAN_QR_CODE
                                if ev_kind == "session.status" || ev_kind == "history.synced" {
                                    match new_status.as_deref() {
                                        Some("SCAN_QR_CODE") => {
                                            if let Ok(client) = build_client_for_instance(
                                                &storage,
                                                &keyring,
                                                embedded_api_key.as_deref(),
                                                &inst_id,
                                            )
                                            .await
                                            {
                                                if let Ok(qr_raw) = client.get_qr(&session_name).await {
                                                    emit(AppEvent::QrLoaded {
                                                        session_name,
                                                        qr_raw,
                                                    });
                                                }
                                            }
                                        }
                                        Some("WORKING") => {
                                            emit(AppEvent::QrCleared);
                                            let acc_id = format!("{inst_id}:{session_name}");
                                            if let Ok(client) = build_client_for_instance(
                                                &storage,
                                                &keyring,
                                                embedded_api_key.as_deref(),
                                                &inst_id,
                                            )
                                            .await
                                            {
                                                if let Ok(chats) =
                                                    client.list_chats(&acc_id, &session_name, 50, 0).await
                                                {
                                                    for c in &chats {
                                                        let _ = storage.upsert_chat(c).await;
                                                    }
                                                    if let Ok(updated) = storage.list_chats(&acc_id, 50, 0).await {
                                                        emit(AppEvent::ChatsLoaded {
                                                            account_id: acc_id,
                                                            chats: updated,
                                                            from_cache: false,
                                                        });
                                                    }
                                                }
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                    Some(cmd) = cmd_rx.recv() => {
                        match cmd {
                            AppCommand::Bootstrap => {
                                let retention_days = storage
                                    .get_setting("retention_days")
                                    .await
                                    .ok()
                                    .flatten()
                                    .and_then(|s| s.parse::<i64>().ok())
                                    .unwrap_or(DEFAULT_RETENTION_DAYS);
                                let _ = storage.prune_older_than(retention_days).await;

                                // Start embedded WhatsApp engine automatically
                                if embedded_engine.is_none() {
                                    match EmbeddedEngine::start(&data_dir) {
                                        Ok(eng) => {
                                            let base_url = eng.base_url.clone();
                                            let api_key = eng.api_key.clone();
                                            embedded_api_key = Some(api_key.clone());
                                            embedded_engine = Some(eng);

                                            let inst = WahaInstance {
                                                id: EMBEDDED_INSTANCE_ID.into(),
                                                name: "WhatsApp Lokal (Tertanam)".into(),
                                                base_url: base_url.clone(),
                                                kind: ConnectionKind::Local,
                                                keyring_entry: "embedded:ephemeral".into(),
                                                custom_ca_pem_path: None,
                                                active: true,
                                                created_at: Utc::now(),
                                            };
                                            let _ = storage.upsert_instance(&inst).await;

                                            // Wait briefly for embedded HTTP server to come up
                                            if let Ok(client) = WahaClient::new(
                                                &base_url,
                                                ConnectionKind::Local,
                                                api_key.clone(),
                                                None,
                                            ) {
                                                let mut sessions = Vec::new();
                                                for _ in 0..25 {
                                                    if let Ok(s) = client.list_sessions(true).await {
                                                        sessions = s;
                                                        break;
                                                    }
                                                    tokio::time::sleep(Duration::from_millis(200)).await;
                                                }

                                                for s in &sessions {
                                                    let acc = Account {
                                                        id: EMBEDDED_ACCOUNT_ID.into(),
                                                        instance_id: EMBEDDED_INSTANCE_ID.into(),
                                                        session_name: s.name.clone(),
                                                        me_id: s.me_id.clone(),
                                                        display_name: s
                                                            .me_push_name
                                                            .clone()
                                                            .or_else(|| Some("WhatsApp Lokal".into())),
                                                        status: s.status.clone(),
                                                        engine_name: s.engine_name.clone(),
                                                        read_only: false,
                                                        updated_at: Utc::now(),
                                                    };
                                                    let _ = storage.upsert_account(&acc).await;
                                                }

                                                // Start WebSocket immediately so QR & messages stream live
                                                if let Ok(active) = start_ws_for_instance(
                                                    &storage,
                                                    &keyring,
                                                    embedded_api_key.as_deref(),
                                                    EMBEDDED_INSTANCE_ID,
                                                    WsAuthMode::Header,
                                                    ws_in_tx.clone(),
                                                )
                                                .await
                                                {
                                                    active_ws.insert(EMBEDDED_INSTANCE_ID.into(), active);
                                                }

                                                // Sync existing chats from embedded engine immediately on startup
                                                if let Ok(remote_chats) = client.list_chats(EMBEDDED_ACCOUNT_ID, "default", 50, 0).await {
                                                    for c in &remote_chats {
                                                        let _ = storage.upsert_chat(c).await;
                                                    }
                                                }

                                                // Try fetching initial QR if pairing is needed
                                                for _ in 0..10 {
                                                    if let Ok(qr_raw) = client.get_qr("default").await {
                                                        emit(AppEvent::QrLoaded {
                                                            session_name: "default".into(),
                                                            qr_raw,
                                                        });
                                                        break;
                                                    }
                                                    if let Ok(s) = client.list_sessions(true).await {
                                                        if s.first().map(|x| x.status.as_str()) == Some("WORKING") {
                                                            emit(AppEvent::QrCleared);
                                                            if let Ok(remote_chats) = client.list_chats(EMBEDDED_ACCOUNT_ID, "default", 50, 0).await {
                                                                for c in &remote_chats {
                                                                    let _ = storage.upsert_chat(c).await;
                                                                }
                                                            }
                                                            break;
                                                        }
                                                    }
                                                    tokio::time::sleep(Duration::from_millis(300)).await;
                                                }
                                            }
                                        }
                                        Err(e) => {
                                            emit(AppEvent::StatusNotice(format!(
                                                "Engine tertanam tidak aktif ({e}). Kamu tetap bisa menggunakan WAHA Remote di menu Pengaturan."
                                            )));
                                        }
                                    }
                                }

                                let instances = storage.list_instances().await.unwrap_or_default();
                                let accounts = storage.list_accounts().await.unwrap_or_default();
                                let auto_select = accounts
                                    .iter()
                                    .find(|a| a.id == EMBEDDED_ACCOUNT_ID)
                                    .or_else(|| accounts.first())
                                    .map(|a| a.id.clone());

                                if let Some(ref acc_id) = auto_select {
                                    active_account_id = Some(acc_id.clone());
                                    if let Ok(cached_chats) = storage.list_chats(acc_id, 50, 0).await {
                                        emit(AppEvent::ChatsLoaded {
                                            account_id: acc_id.clone(),
                                            chats: cached_chats,
                                            from_cache: true,
                                        });
                                    }
                                }

                                emit(AppEvent::LoadedState {
                                    instances,
                                    accounts,
                                    retention_days,
                                    auto_select_account: auto_select,
                                });
                            }
                            AppCommand::TestConnection {
                                base_url,
                                kind,
                                api_key,
                                custom_ca_pem_path,
                            } => {
                                let ca_path = custom_ca_pem_path
                                    .as_deref()
                                    .filter(|s| !s.trim().is_empty())
                                    .map(PathBuf::from);
                                match WahaClient::new(&base_url, kind, api_key, ca_path.as_deref()) {
                                    Ok(client) => {
                                        let res = client.test_connection().await;
                                        if !matches!(res, ConnectionTestResult::Ok { .. }) {
                                            let _ = storage
                                                .record_security_event(&SecurityEvent {
                                                    id: Uuid::new_v4().to_string(),
                                                    event_type: "connection_test".into(),
                                                    instance_id: None,
                                                    outcome: res.label(),
                                                    metadata_redacted: format!("mode={}", kind.as_str()),
                                                    created_at: Utc::now(),
                                                })
                                                .await;
                                        }
                                        emit(AppEvent::ConnectionTested(res));
                                    }
                                    Err(e) => {
                                        emit(AppEvent::ConnectionTested(
                                            ConnectionTestResult::InvalidUrl(e.to_string()),
                                        ));
                                    }
                                }
                            }
                            AppCommand::SaveInstance {
                                name,
                                base_url,
                                kind,
                                api_key,
                                custom_ca_pem_path,
                            } => {
                                if let Err(e) = validate_endpoint_url(&base_url, kind) {
                                    emit(AppEvent::Error(e.to_string()));
                                    continue;
                                }
                                let instance_id = Uuid::new_v4().to_string();
                                let keyring_entry = format!("instance:{instance_id}");

                                if let Err(e) = keyring.save_secret(&keyring_entry, &api_key) {
                                    emit(AppEvent::Error(e.to_string()));
                                    continue;
                                }

                                let inst = WahaInstance {
                                    id: instance_id,
                                    name: if name.trim().is_empty() {
                                        base_url.clone()
                                    } else {
                                        name.trim().to_string()
                                    },
                                    base_url,
                                    kind,
                                    keyring_entry,
                                    custom_ca_pem_path: custom_ca_pem_path
                                        .filter(|s| !s.trim().is_empty()),
                                    active: true,
                                    created_at: Utc::now(),
                                };

                                match storage.upsert_instance(&inst).await {
                                    Ok(()) => {
                                        emit(AppEvent::InstanceSaved(inst));
                                        let instances = storage.list_instances().await.unwrap_or_default();
                                        let accounts = storage.list_accounts().await.unwrap_or_default();
                                        emit(AppEvent::LoadedState {
                                            instances,
                                            accounts,
                                            retention_days: DEFAULT_RETENTION_DAYS,
                                            auto_select_account: None,
                                        });
                                    }
                                    Err(e) => emit(AppEvent::Error(e.to_string())),
                                }
                            }
                            AppCommand::ConnectWebSocket { instance_id, auth_mode } => {
                                if let Some(old) = active_ws.remove(&instance_id) {
                                    old.abort();
                                }
                                match start_ws_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &instance_id,
                                    auth_mode,
                                    ws_in_tx.clone(),
                                )
                                .await
                                {
                                    Ok(active) => {
                                        active_ws.insert(instance_id, active);
                                    }
                                    Err(e) => emit(AppEvent::Error(e)),
                                }
                            }
                            AppCommand::DisconnectWebSocket { instance_id } => {
                                if let Some(old) = active_ws.remove(&instance_id) {
                                    old.abort();
                                }
                                emit(AppEvent::WsStatusChanged {
                                    instance_id,
                                    state: WsConnectionState::Disconnected,
                                });
                            }
                            AppCommand::RefreshSessions {
                                instance_id,
                                include_stopped,
                            } => {
                                let client = match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &instance_id,
                                )
                                .await
                                {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::Error(e));
                                        continue;
                                    }
                                };
                                match client.list_sessions(include_stopped).await {
                                    Ok(sessions) => {
                                        for s in &sessions {
                                            let acc = Account {
                                                id: format!("{instance_id}:{}", s.name),
                                                instance_id: instance_id.clone(),
                                                session_name: s.name.clone(),
                                                me_id: s.me_id.clone(),
                                                display_name: s.me_push_name.clone(),
                                                status: s.status.clone(),
                                                engine_name: s.engine_name.clone(),
                                                read_only: false,
                                                updated_at: Utc::now(),
                                            };
                                            if let Err(e) = storage.upsert_account(&acc).await {
                                                emit(AppEvent::Error(e.to_string()));
                                            }
                                        }
                                        let accounts = storage.list_accounts().await.unwrap_or_default();
                                        emit(AppEvent::SessionsRefreshed {
                                            instance_id,
                                            sessions,
                                            accounts,
                                        });
                                    }
                                    Err(e) => emit(AppEvent::Error(e.to_string())),
                                }
                            }
                            AppCommand::FetchQr {
                                instance_id,
                                session_name,
                            } => {
                                let client = match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &instance_id,
                                )
                                .await
                                {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::Error(e));
                                        continue;
                                    }
                                };
                                match client.get_qr(&session_name).await {
                                    Ok(qr_raw) => emit(AppEvent::QrLoaded {
                                        session_name,
                                        qr_raw,
                                    }),
                                    Err(e) => emit(AppEvent::Error(e.to_string())),
                                }
                            }
                            AppCommand::SelectAccount { account_id } => {
                                active_account_id = Some(account_id.clone());
                                active_chat_id = None;

                                if let Ok(cached_chats) = storage.list_chats(&account_id, 50, 0).await {
                                    emit(AppEvent::ChatsLoaded {
                                        account_id: account_id.clone(),
                                        chats: cached_chats,
                                        from_cache: true,
                                    });
                                }

                                if let Some(acc) = find_account(&storage, &account_id).await {
                                    if !active_ws.contains_key(&acc.instance_id) {
                                        if let Ok(active) = start_ws_for_instance(
                                            &storage,
                                            &keyring,
                                            embedded_api_key.as_deref(),
                                            &acc.instance_id,
                                            WsAuthMode::Header,
                                            ws_in_tx.clone(),
                                        )
                                        .await
                                        {
                                            active_ws.insert(acc.instance_id.clone(), active);
                                        }
                                    }

                                    if let Ok(client) = build_client_for_instance(
                                        &storage,
                                        &keyring,
                                        embedded_api_key.as_deref(),
                                        &acc.instance_id,
                                    )
                                    .await
                                    {
                                        if acc.status == "SCAN_QR_CODE" {
                                            if let Ok(qr_raw) = client.get_qr(&acc.session_name).await {
                                                emit(AppEvent::QrLoaded {
                                                    session_name: acc.session_name.clone(),
                                                    qr_raw,
                                                });
                                            }
                                        } else {
                                            emit(AppEvent::QrCleared);
                                        }

                                        if let Ok(remote_chats) =
                                            client.list_chats(&acc.id, &acc.session_name, 50, 0).await
                                        {
                                            for c in &remote_chats {
                                                let _ = storage.upsert_chat(c).await;
                                            }
                                            if let Ok(updated) = storage.list_chats(&account_id, 50, 0).await {
                                                emit(AppEvent::ChatsLoaded {
                                                    account_id,
                                                    chats: updated,
                                                    from_cache: false,
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                            AppCommand::SelectChat {
                                account_id,
                                chat_id,
                            } => {
                                active_account_id = Some(account_id.clone());
                                active_chat_id = Some(chat_id.clone());

                                if let Ok(cached) = storage.list_messages(&account_id, &chat_id, 50, 0).await {
                                    emit(AppEvent::MessagesLoaded {
                                        account_id: account_id.clone(),
                                        chat_id: chat_id.clone(),
                                        messages: cached,
                                        from_cache: true,
                                    });
                                }

                                backfill_chat(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &account_id,
                                    &chat_id,
                                    &emit,
                                )
                                .await;
                            }
                            AppCommand::StartNewChat {
                                account_id,
                                phone_or_jid,
                            } => {
                                let normalized = normalize_chat_id(&phone_or_jid);
                                if normalized.is_empty() {
                                    emit(AppEvent::Error("Nomor WhatsApp tidak valid".into()));
                                    continue;
                                }
                                let chat = Chat {
                                    account_id: account_id.clone(),
                                    chat_id: normalized.clone(),
                                    name: phone_or_jid.trim().to_string(),
                                    unread_count: 0,
                                    last_message_ts: Some(Utc::now().timestamp()),
                                    last_message_preview: None,
                                    picture_ref: None,
                                };
                                let _ = storage.upsert_chat(&chat).await;
                                if let Ok(updated) = storage.list_chats(&account_id, 50, 0).await {
                                    emit(AppEvent::ChatsLoaded {
                                        account_id: account_id.clone(),
                                        chats: updated,
                                        from_cache: false,
                                    });
                                }
                                active_account_id = Some(account_id.clone());
                                active_chat_id = Some(normalized.clone());
                                let msgs = storage
                                    .list_messages(&account_id, &normalized, 50, 0)
                                    .await
                                    .unwrap_or_default();
                                emit(AppEvent::MessagesLoaded {
                                    account_id,
                                    chat_id: normalized,
                                    messages: msgs,
                                    from_cache: true,
                                });
                            }
                            AppCommand::SendMessage {
                                account_id,
                                chat_id,
                                text,
                            } => {
                                if let Err(e) = rate_limiter.check_and_record(&account_id) {
                                    emit(AppEvent::SendResult {
                                        chat_id,
                                        outcome: Err(e.to_string()),
                                    });
                                    continue;
                                }
                                let Some(acc) = find_account(&storage, &account_id).await else {
                                    emit(AppEvent::SendResult {
                                        chat_id,
                                        outcome: Err("Akun tidak ditemukan".into()),
                                    });
                                    continue;
                                };
                                let client = match build_client_for_instance(
                                    &storage,
                                    &keyring,
                                    embedded_api_key.as_deref(),
                                    &acc.instance_id,
                                )
                                .await
                                {
                                    Ok(c) => c,
                                    Err(e) => {
                                        emit(AppEvent::SendResult {
                                            chat_id,
                                            outcome: Err(e),
                                        });
                                        continue;
                                    }
                                };

                                match client.send_text(&acc.session_name, &chat_id, &text).await {
                                    Ok(SendOutcome::Sent { message_id }) => {
                                        let msg = Message {
                                            account_id: acc.id.clone(),
                                            message_id: message_id
                                                .clone()
                                                .unwrap_or_else(|| format!("local-{}", Uuid::new_v4())),
                                            chat_id: chat_id.clone(),
                                            direction: MessageDirection::Outbound,
                                            msg_type: "text".into(),
                                            body: text,
                                            media_ref: None,
                                            ack: 1,
                                            timestamp: Utc::now().timestamp(),
                                            is_edited: false,
                                            is_revoked: false,
                                        };
                                        let _ = storage.upsert_message(&msg).await;
                                        if let Ok(fresh) =
                                            storage.list_messages(&acc.id, &chat_id, 50, 0).await
                                        {
                                            emit(AppEvent::MessagesLoaded {
                                                account_id: acc.id.clone(),
                                                chat_id: chat_id.clone(),
                                                messages: fresh,
                                                from_cache: false,
                                            });
                                        }
                                        emit(AppEvent::SendResult {
                                            chat_id,
                                            outcome: Ok(SendOutcome::Sent { message_id }),
                                        });
                                    }
                                    Ok(SendOutcome::AmbiguousTimeout) => {
                                        emit(AppEvent::SendResult {
                                            chat_id,
                                            outcome: Ok(SendOutcome::AmbiguousTimeout),
                                        });
                                    }
                                    Ok(SendOutcome::ReadOnly403) => {
                                        let mut ro_acc = acc.clone();
                                        ro_acc.read_only = true;
                                        let _ = storage.upsert_account(&ro_acc).await;
                                        emit(AppEvent::SendResult {
                                            chat_id,
                                            outcome: Ok(SendOutcome::ReadOnly403),
                                        });
                                    }
                                    Err(e) => {
                                        emit(AppEvent::SendResult {
                                            chat_id,
                                            outcome: Err(e.to_string()),
                                        });
                                    }
                                }
                            }
                            AppCommand::SearchLocal { account_id, query } => {
                                match storage.search_messages(&account_id, &query, 50).await {
                                    Ok(results) => emit(AppEvent::SearchResults(results)),
                                    Err(e) => emit(AppEvent::Error(e.to_string())),
                                }
                            }
                            AppCommand::WipeAccount { account_id } => {
                                match storage.delete_account_and_data(&account_id).await {
                                    Ok(()) => {
                                        emit(AppEvent::AccountWiped {
                                            account_id,
                                            guidance: "Cache pesan dan metadata akun lokal telah dihapus. Cabut juga perangkat tertaut di WhatsApp ponsel bila diperlukan.".into(),
                                        });
                                        let instances = storage.list_instances().await.unwrap_or_default();
                                        let accounts = storage.list_accounts().await.unwrap_or_default();
                                        emit(AppEvent::LoadedState {
                                            instances,
                                            accounts,
                                            retention_days: DEFAULT_RETENTION_DAYS,
                                            auto_select_account: None,
                                        });
                                    }
                                    Err(e) => emit(AppEvent::Error(e.to_string())),
                                }
                            }
                            AppCommand::WipeInstance { instance_id } => {
                                if let Some(old) = active_ws.remove(&instance_id) {
                                    old.abort();
                                }
                                if instance_id == EMBEDDED_INSTANCE_ID {
                                    embedded_engine.take();
                                    embedded_api_key = None;
                                    let _ = std::fs::remove_dir_all(data_dir.join("engine"));
                                } else if let Ok(instances) = storage.list_instances().await {
                                    if let Some(inst) = instances.into_iter().find(|i| i.id == instance_id) {
                                        let _ = keyring.delete_secret(&inst.keyring_entry);
                                    }
                                }
                                match storage.delete_instance(&instance_id).await {
                                    Ok(()) => {
                                        emit(AppEvent::QrCleared);
                                        emit(AppEvent::InstanceWiped {
                                            instance_id,
                                            guidance: "Instance, seluruh cache lokal, sesi lokal, dan secret di OS Keyring telah dihapus (FR-017).".into(),
                                        });
                                        let instances = storage.list_instances().await.unwrap_or_default();
                                        let accounts = storage.list_accounts().await.unwrap_or_default();
                                        emit(AppEvent::LoadedState {
                                            instances,
                                            accounts,
                                            retention_days: DEFAULT_RETENTION_DAYS,
                                            auto_select_account: None,
                                        });
                                    }
                                    Err(e) => emit(AppEvent::Error(e.to_string())),
                                }
                            }
                            AppCommand::UpdateRetentionDays(days) => {
                                let clamped = days.clamp(1, 365);
                                let _ = storage
                                    .set_setting("retention_days", &clamped.to_string())
                                    .await;
                                let pruned = storage.prune_older_than(clamped).await.unwrap_or(0);
                                emit(AppEvent::StatusNotice(format!(
                                    "Retensi diperbarui menjadi {clamped} hari ({pruned} entri lama dipangkas)."
                                )));
                            }
                            AppCommand::LoadSecurityEvents => {
                                let evs = storage.list_security_events(50).await.unwrap_or_default();
                                emit(AppEvent::SecurityEventsLoaded(evs));
                            }
                        }
                    }
                    else => break,
                }
            }
        });
    });

    WorkerHandle { cmd_tx, evt_rx }
}

fn normalize_chat_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.contains('@') {
        return trimmed.to_string();
    }
    let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        String::new()
    } else {
        format!("{digits}@s.whatsapp.net")
    }
}

async fn start_ws_for_instance(
    storage: &Storage,
    keyring: &KeyringStore,
    embedded_api_key: Option<&str>,
    instance_id: &str,
    auth_mode: WsAuthMode,
    ws_in_tx: tokio_mpsc::Sender<(String, WsClientEvent)>,
) -> Result<ActiveWs, String> {
    let instances = storage.list_instances().await.map_err(|e| e.to_string())?;
    let inst = instances
        .into_iter()
        .find(|i| i.id == instance_id)
        .ok_or_else(|| "Instance WAHA tidak ditemukan".to_string())?;

    let api_key = if instance_id == EMBEDDED_INSTANCE_ID {
        embedded_api_key
            .map(|s| s.to_string())
            .ok_or_else(|| "Engine lokal tertanam belum aktif".to_string())?
    } else {
        keyring
            .load_secret(&inst.keyring_entry)
            .map_err(|e| e.to_string())?
    };

    let (mut rx, listener_handle) = spawn_ws_listener(WsConfig {
        base_url: inst.base_url,
        mode: inst.kind,
        session_filter: "*".into(),
        api_key,
        auth_mode,
    });

    let inst_id_owned = instance_id.to_string();
    let forwarder_handle = tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            if ws_in_tx.send((inst_id_owned.clone(), ev)).await.is_err() {
                break;
            }
        }
    });

    Ok(ActiveWs {
        listener_handle,
        forwarder_handle,
        was_reconnecting: false,
    })
}

async fn handle_waha_ws_event<F>(
    storage: &Storage,
    instance_id: &str,
    env: WsEnvelopeDto,
    emit: &F,
) where
    F: Fn(AppEvent),
{
    let session = env.session.as_deref().unwrap_or("default");
    let account_id = format!("{instance_id}:{session}");
    let now_ts = Utc::now().timestamp();

    let is_new = storage
        .record_seen_event(&account_id, &env.dedupe_event_id(), now_ts)
        .await
        .unwrap_or(true);
    if !is_new {
        return;
    }

    match env.event.as_str() {
        "message" | "message.any" => {
            if let Ok(dto) = serde_json::from_value::<MessageDto>(env.payload) {
                let msg = dto.into_domain(&account_id, "unknown");
                let _ = storage.upsert_message(&msg).await;
                let _ = storage
                    .upsert_chat(&Chat {
                        account_id: account_id.clone(),
                        chat_id: msg.chat_id.clone(),
                        name: msg.chat_id.clone(),
                        unread_count: if msg.direction == MessageDirection::Inbound {
                            1
                        } else {
                            0
                        },
                        last_message_ts: Some(msg.timestamp),
                        last_message_preview: Some(msg.body.clone()),
                        picture_ref: None,
                    })
                    .await;
                if msg.timestamp > 0 {
                    let _ = storage
                        .upsert_sync_cursor(&SyncCursor {
                            account_id: account_id.clone(),
                            chat_id: msg.chat_id.clone(),
                            last_synced_ts: msg.timestamp,
                        })
                        .await;
                }
                emit(AppEvent::IncomingMessage {
                    account_id,
                    chat_id: msg.chat_id.clone(),
                    message: msg,
                });
            }
        }
        "message.edited" => {
            if let Ok(dto) = serde_json::from_value::<MessageDto>(env.payload) {
                let mut msg = dto.into_domain(&account_id, "unknown");
                msg.is_edited = true;
                let _ = storage.upsert_message(&msg).await;
                emit(AppEvent::IncomingMessage {
                    account_id,
                    chat_id: msg.chat_id.clone(),
                    message: msg,
                });
            }
        }
        "message.revoked" => {
            if let Ok(dto) = serde_json::from_value::<MessageDto>(env.payload) {
                let mut msg = dto.into_domain(&account_id, "unknown");
                msg.is_revoked = true;
                let _ = storage.upsert_message(&msg).await;
                emit(AppEvent::IncomingMessage {
                    account_id,
                    chat_id: msg.chat_id.clone(),
                    message: msg,
                });
            }
        }
        "session.status" => {
            if let Some(status) = env.payload.get("status").and_then(|v| v.as_str()) {
                if let Some(mut acc) = find_account(storage, &account_id).await {
                    acc.status = status.to_string();
                    acc.updated_at = Utc::now();
                    let _ = storage.upsert_account(&acc).await;
                }
                emit(AppEvent::SessionStatusUpdated {
                    account_id,
                    status: status.to_string(),
                });
            }
        }
        _ => {}
    }
}

async fn backfill_chat<F>(
    storage: &Storage,
    keyring: &KeyringStore,
    embedded_api_key: Option<&str>,
    account_id: &str,
    chat_id: &str,
    emit: &F,
) where
    F: Fn(AppEvent),
{
    let Some(acc) = find_account(storage, account_id).await else {
        return;
    };
    let Ok(client) =
        build_client_for_instance(storage, keyring, embedded_api_key, &acc.instance_id).await
    else {
        return;
    };
    let since_ts = storage
        .get_sync_cursor(account_id, chat_id)
        .await
        .ok()
        .flatten();
    if let Ok(msgs) = client
        .list_messages(&acc.id, &acc.session_name, chat_id, 50, since_ts)
        .await
    {
        let mut max_ts = since_ts.unwrap_or(0);
        for m in &msgs {
            max_ts = max_ts.max(m.timestamp);
            let _ = storage.upsert_message(m).await;
        }
        if max_ts > 0 {
            let _ = storage
                .upsert_sync_cursor(&SyncCursor {
                    account_id: account_id.to_string(),
                    chat_id: chat_id.to_string(),
                    last_synced_ts: max_ts,
                })
                .await;
        }
        if let Ok(fresh) = storage.list_messages(account_id, chat_id, 50, 0).await {
            emit(AppEvent::MessagesLoaded {
                account_id: account_id.to_string(),
                chat_id: chat_id.to_string(),
                messages: fresh,
                from_cache: false,
            });
        }
    }
}

async fn find_account(storage: &Storage, account_id: &str) -> Option<Account> {
    storage
        .list_accounts()
        .await
        .ok()?
        .into_iter()
        .find(|a| a.id == account_id)
}

async fn build_client_for_instance(
    storage: &Storage,
    keyring: &KeyringStore,
    embedded_api_key: Option<&str>,
    instance_id: &str,
) -> Result<WahaClient, String> {
    let instances = storage.list_instances().await.map_err(|e| e.to_string())?;
    let inst = instances
        .into_iter()
        .find(|i| i.id == instance_id)
        .ok_or_else(|| "Instance WAHA tidak ditemukan".to_string())?;
    let api_key = if instance_id == EMBEDDED_INSTANCE_ID {
        embedded_api_key
            .map(|s| s.to_string())
            .ok_or_else(|| "Engine lokal tertanam belum aktif".to_string())?
    } else {
        keyring
            .load_secret(&inst.keyring_entry)
            .map_err(|e| e.to_string())?
    };
    let ca_path = inst.custom_ca_pem_path.as_deref().map(PathBuf::from);
    WahaClient::new(&inst.base_url, inst.kind, api_key, ca_path.as_deref())
        .map_err(|e| e.to_string())
}
