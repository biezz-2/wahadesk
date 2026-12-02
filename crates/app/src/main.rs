mod worker;

use directories::ProjectDirs;
use eframe::egui;
use std::collections::HashMap;
use std::path::PathBuf;
use wahadesk_core::{
    Account, Chat, ConnectionKind, ConnectionTestResult, Message, MessageDirection, SecurityEvent,
    WahaInstance,
};
use wahadesk_storage::DEFAULT_RETENTION_DAYS;
use wahadesk_waha_client::{SendOutcome, WsAuthMode};
use worker::{spawn_worker, AppCommand, AppEvent, WorkerHandle, WsConnectionState};

fn main() -> eframe::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let db_path = default_db_path();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1160.0, 740.0])
            .with_min_inner_size([820.0, 520.0])
            .with_title("WahaDesk v0.2"),
        ..Default::default()
    };

    eframe::run_native(
        "WahaDesk v0.2",
        options,
        Box::new(move |cc| Ok(Box::new(WahaDeskApp::new(cc.egui_ctx.clone(), db_path)))),
    )
}

fn default_db_path() -> PathBuf {
    if let Some(dirs) = ProjectDirs::from("io", "wahadesk", "WahaDesk") {
        dirs.data_local_dir().join("cache.db")
    } else {
        PathBuf::from("wahadesk-cache.db")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveModal {
    None,
    AddInstance,
    LocalWizard,
    Settings,
    ConfirmWipeAll,
}

struct WahaDeskApp {
    worker: WorkerHandle,
    instances: Vec<WahaInstance>,
    accounts: Vec<Account>,
    ws_states: HashMap<String, WsConnectionState>,
    ws_auth_mode: WsAuthMode,
    selected_account_id: Option<String>,
    chats: Vec<Chat>,
    selected_chat_id: Option<String>,
    messages: Vec<Message>,
    search_query: String,
    search_results: Vec<Message>,
    composer_text: String,
    sending_in_flight: bool,
    ambiguous_send_warning: bool,
    qr_display: Option<(String, String)>,

    // Add instance form state (API key cleared immediately after save)
    form_name: String,
    form_url: String,
    form_kind: ConnectionKind,
    form_api_key: String,
    form_ca_path: String,
    last_test_result: Option<ConnectionTestResult>,

    // Settings & diagnostics
    retention_days: i64,
    security_events: Vec<SecurityEvent>,
    modal: ActiveModal,
    banner_info: Option<String>,
    banner_error: Option<String>,
}

impl WahaDeskApp {
    fn new(ctx: egui::Context, db_path: PathBuf) -> Self {
        let worker = spawn_worker(ctx, db_path);
        let _ = worker.cmd_tx.send(AppCommand::Bootstrap);

        Self {
            worker,
            instances: Vec::new(),
            accounts: Vec::new(),
            ws_states: HashMap::new(),
            ws_auth_mode: WsAuthMode::Header,
            selected_account_id: None,
            chats: Vec::new(),
            selected_chat_id: None,
            messages: Vec::new(),
            search_query: String::new(),
            search_results: Vec::new(),
            composer_text: String::new(),
            sending_in_flight: false,
            ambiguous_send_warning: false,
            qr_display: None,
            form_name: "WAHA Local".into(),
            form_url: "http://127.0.0.1:3000".into(),
            form_kind: ConnectionKind::Local,
            form_api_key: String::new(),
            form_ca_path: String::new(),
            last_test_result: None,
            retention_days: DEFAULT_RETENTION_DAYS,
            security_events: Vec::new(),
            modal: ActiveModal::None,
            banner_info: None,
            banner_error: None,
        }
    }

    fn drain_events(&mut self) {
        while let Ok(ev) = self.worker.evt_rx.try_recv() {
            match ev {
                AppEvent::LoadedState {
                    instances,
                    accounts,
                    retention_days,
                } => {
                    self.instances = instances;
                    self.accounts = accounts;
                    self.retention_days = retention_days;
                }
                AppEvent::ConnectionTested(res) => {
                    self.last_test_result = Some(res);
                }
                AppEvent::InstanceSaved(inst) => {
                    self.form_api_key.clear();
                    self.banner_error = None;
                    self.banner_info = Some(format!(
                        "Instance '{}' tersimpan. API key disimpan aman di OS Keyring.",
                        inst.name
                    ));
                    self.modal = ActiveModal::None;
                    let _ = self.worker.cmd_tx.send(AppCommand::RefreshSessions {
                        instance_id: inst.id.clone(),
                        include_stopped: true,
                    });
                    let _ = self.worker.cmd_tx.send(AppCommand::ConnectWebSocket {
                        instance_id: inst.id,
                        auth_mode: self.ws_auth_mode,
                    });
                }
                AppEvent::SessionsRefreshed { accounts, .. } => {
                    self.accounts = accounts;
                    self.banner_error = None;
                }
                AppEvent::QrLoaded {
                    session_name,
                    qr_raw,
                } => {
                    self.qr_display = Some((session_name, qr_raw));
                }
                AppEvent::ChatsLoaded {
                    account_id, chats, ..
                } => {
                    if self.selected_account_id.as_deref() == Some(account_id.as_str()) {
                        self.chats = chats;
                    }
                }
                AppEvent::MessagesLoaded {
                    account_id,
                    chat_id,
                    messages,
                    ..
                } => {
                    if self.selected_account_id.as_deref() == Some(account_id.as_str())
                        && self.selected_chat_id.as_deref() == Some(chat_id.as_str())
                    {
                        self.messages = messages;
                    }
                }
                AppEvent::IncomingMessage {
                    account_id,
                    chat_id,
                    message,
                } => {
                    if self.selected_account_id.as_deref() == Some(account_id.as_str()) {
                        // Update chat list preview live
                        if let Some(chat) = self.chats.iter_mut().find(|c| c.chat_id == chat_id) {
                            chat.last_message_ts = Some(message.timestamp);
                            chat.last_message_preview = Some(message.body.clone());
                            if self.selected_chat_id.as_deref() != Some(chat_id.as_str())
                                && message.direction == MessageDirection::Inbound
                            {
                                chat.unread_count += 1;
                            }
                        } else {
                            self.chats.insert(
                                0,
                                Chat {
                                    account_id: account_id.clone(),
                                    chat_id: chat_id.clone(),
                                    name: chat_id.clone(),
                                    unread_count: 1,
                                    last_message_ts: Some(message.timestamp),
                                    last_message_preview: Some(message.body.clone()),
                                    picture_ref: None,
                                },
                            );
                        }

                        // Append or update open conversation live
                        if self.selected_chat_id.as_deref() == Some(chat_id.as_str()) {
                            if let Some(existing) = self
                                .messages
                                .iter_mut()
                                .find(|m| m.message_id == message.message_id)
                            {
                                *existing = message;
                            } else {
                                self.messages.push(message);
                            }
                        }
                    }
                }
                AppEvent::SessionStatusUpdated { account_id, status } => {
                    if let Some(acc) = self.accounts.iter_mut().find(|a| a.id == account_id) {
                        acc.status = status;
                    }
                }
                AppEvent::WsStatusChanged { instance_id, state } => {
                    self.ws_states.insert(instance_id, state);
                }
                AppEvent::SendResult { outcome, .. } => {
                    self.sending_in_flight = false;
                    match outcome {
                        Ok(SendOutcome::Sent { .. }) => {
                            self.composer_text.clear();
                            self.ambiguous_send_warning = false;
                            self.banner_error = None;
                        }
                        Ok(SendOutcome::AmbiguousTimeout) => {
                            self.ambiguous_send_warning = true;
                        }
                        Ok(SendOutcome::ReadOnly403) => {
                            if let Some(acc) = self.current_account_mut() {
                                acc.read_only = true;
                            }
                            self.banner_info = Some(
                                "Mode baca-saja (403): API key tidak memiliki scope 'send' (FR-022)."
                                    .into(),
                            );
                        }
                        Err(e) => {
                            self.banner_error = Some(e);
                        }
                    }
                }
                AppEvent::SearchResults(res) => {
                    self.search_results = res;
                }
                AppEvent::AccountWiped {
                    account_id,
                    guidance,
                } => {
                    if self.selected_account_id.as_deref() == Some(account_id.as_str()) {
                        self.selected_account_id = None;
                        self.selected_chat_id = None;
                        self.chats.clear();
                        self.messages.clear();
                    }
                    self.banner_info = Some(guidance);
                }
                AppEvent::InstanceWiped {
                    instance_id,
                    guidance,
                } => {
                    self.ws_states.remove(&instance_id);
                    self.selected_account_id = None;
                    self.selected_chat_id = None;
                    self.chats.clear();
                    self.messages.clear();
                    self.banner_info = Some(guidance);
                    self.modal = ActiveModal::None;
                }
                AppEvent::SecurityEventsLoaded(evs) => {
                    self.security_events = evs;
                }
                AppEvent::StatusNotice(msg) => {
                    self.banner_info = Some(msg);
                }
                AppEvent::Error(err) => {
                    self.banner_error = Some(err);
                }
            }
        }
    }

    fn current_account(&self) -> Option<&Account> {
        let id = self.selected_account_id.as_deref()?;
        self.accounts.iter().find(|a| a.id == id)
    }

    fn current_account_mut(&mut self) -> Option<&mut Account> {
        let id = self.selected_account_id.clone()?;
        self.accounts.iter_mut().find(|a| a.id == id)
    }

    fn trigger_send(&mut self) {
        if self.sending_in_flight || self.composer_text.trim().is_empty() {
            return;
        }
        let Some(account_id) = self.selected_account_id.clone() else {
            return;
        };
        let Some(chat_id) = self.selected_chat_id.clone() else {
            return;
        };
        self.sending_in_flight = true;
        self.ambiguous_send_warning = false;
        let _ = self.worker.cmd_tx.send(AppCommand::SendMessage {
            account_id,
            chat_id,
            text: self.composer_text.trim().to_string(),
        });
    }
}

impl eframe::App for WahaDeskApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Event-driven updates only — no fixed-timer repaint while idle (NFR-02, fixes A10).
        self.drain_events();

        egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("WahaDesk v0.2");
                ui.separator();
                if ui.button("+ Tambah Instance").clicked() {
                    self.last_test_result = None;
                    self.modal = ActiveModal::AddInstance;
                }
                if ui.button("Wizard WAHA Local").clicked() {
                    self.modal = ActiveModal::LocalWizard;
                }
                if ui.button("Pengaturan & Keamanan").clicked() {
                    let _ = self.worker.cmd_tx.send(AppCommand::LoadSecurityEvents);
                    self.modal = ActiveModal::Settings;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(
                            egui::RichText::new("Putuskan & Hapus Semua")
                                .color(egui::Color32::from_rgb(220, 70, 70)),
                        )
                        .clicked()
                    {
                        self.modal = ActiveModal::ConfirmWipeAll;
                    }
                    ui.separator();
                    if let Some(acc) = self.current_account() {
                        let st = self
                            .ws_states
                            .get(&acc.instance_id)
                            .unwrap_or(&WsConnectionState::Disconnected);
                        let (label, color) = match st {
                            WsConnectionState::Connected => (
                                "WS: Terhubung".to_string(),
                                egui::Color32::from_rgb(80, 200, 120),
                            ),
                            WsConnectionState::Reconnecting {
                                attempt,
                                backoff_secs,
                            } => (
                                format!("WS: Reconnect #{attempt} ({backoff_secs}d)"),
                                egui::Color32::from_rgb(230, 180, 60),
                            ),
                            WsConnectionState::Disconnected => (
                                "WS: Terputus".to_string(),
                                egui::Color32::from_rgb(150, 150, 150),
                            ),
                        };
                        ui.colored_label(color, label);
                    }
                });
            });
        });

        if let Some(err) = self.banner_error.clone() {
            egui::TopBottomPanel::top("error_banner").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(egui::Color32::from_rgb(230, 80, 80), format!("Galat: {err}"));
                    if ui.small_button("Tutup").clicked() {
                        self.banner_error = None;
                    }
                });
            });
        }

        if let Some(info) = self.banner_info.clone() {
            egui::TopBottomPanel::top("info_banner").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(egui::Color32::from_rgb(80, 190, 120), info);
                    if ui.small_button("Tutup").clicked() {
                        self.banner_info = None;
                    }
                });
            });
        }

        egui::SidePanel::left("accounts_and_chats")
            .resizable(true)
            .default_width(290.0)
            .show(ctx, |ui| {
                ui.strong("Instance & Akun (H1 Multi-Akun)");
                if self.instances.is_empty() {
                    ui.label("Belum ada instance. Klik '+ Tambah Instance' atau 'Wizard WAHA Local'.");
                } else {
                    for inst in self.instances.clone() {
                        ui.horizontal(|ui| {
                            ui.label(format!(
                                "[{}] {}",
                                inst.kind.as_str().to_uppercase(),
                                inst.name
                            ));
                            if ui.small_button("Segarkan").clicked() {
                                let _ = self.worker.cmd_tx.send(AppCommand::RefreshSessions {
                                    instance_id: inst.id.clone(),
                                    include_stopped: true,
                                });
                            }
                            let is_connected = matches!(
                                self.ws_states.get(&inst.id),
                                Some(WsConnectionState::Connected)
                            );
                            if is_connected {
                                if ui.small_button("Putus WS").clicked() {
                                    let _ =
                                        self.worker.cmd_tx.send(AppCommand::DisconnectWebSocket {
                                            instance_id: inst.id.clone(),
                                        });
                                }
                            } else if ui.small_button("WS").clicked() {
                                let _ = self.worker.cmd_tx.send(AppCommand::ConnectWebSocket {
                                    instance_id: inst.id.clone(),
                                    auth_mode: self.ws_auth_mode,
                                });
                            }
                        });
                    }
                }

                ui.add_space(6.0);
                for acc in self.accounts.clone() {
                    let selected = self.selected_account_id.as_deref() == Some(acc.id.as_str());
                    let label = format!(
                        "{} ({}) [{}]",
                        acc.display_name
                            .as_deref()
                            .unwrap_or(&acc.session_name),
                        acc.engine_name.as_deref().unwrap_or("?"),
                        acc.status
                    );
                    ui.horizontal(|ui| {
                        if ui.selectable_label(selected, label).clicked() {
                            self.selected_account_id = Some(acc.id.clone());
                            self.selected_chat_id = None;
                            self.messages.clear();
                            self.qr_display = None;
                            let _ = self.worker.cmd_tx.send(AppCommand::SelectAccount {
                                account_id: acc.id.clone(),
                            });
                        }
                        if acc.status == "SCAN_QR_CODE" && ui.small_button("QR").clicked() {
                            let _ = self.worker.cmd_tx.send(AppCommand::FetchQr {
                                instance_id: acc.instance_id.clone(),
                                session_name: acc.session_name.clone(),
                            });
                        }
                    });
                }

                ui.add_space(8.0);
                ui.strong("Daftar Chat (maks 50/halaman)");
                ui.horizontal(|ui| {
                    let resp = ui.text_edit_singleline(&mut self.search_query);
                    if resp.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                        && !self.search_query.trim().is_empty()
                    {
                        if let Some(acc_id) = self.selected_account_id.clone() {
                            let _ = self.worker.cmd_tx.send(AppCommand::SearchLocal {
                                account_id: acc_id,
                                query: self.search_query.trim().to_string(),
                            });
                        }
                    }
                    if ui.small_button("Cari").clicked() && !self.search_query.trim().is_empty() {
                        if let Some(acc_id) = self.selected_account_id.clone() {
                            let _ = self.worker.cmd_tx.send(AppCommand::SearchLocal {
                                account_id: acc_id,
                                query: self.search_query.trim().to_string(),
                            });
                        }
                    }
                });

                egui::ScrollArea::vertical().show(ui, |ui| {
                    for chat in self.chats.clone() {
                        let is_selected =
                            self.selected_chat_id.as_deref() == Some(chat.chat_id.as_str());
                        let title = if chat.unread_count > 0 {
                            format!("{} ({})", chat.name, chat.unread_count)
                        } else {
                            chat.name.clone()
                        };
                        if ui.selectable_label(is_selected, title).clicked() {
                            self.selected_chat_id = Some(chat.chat_id.clone());
                            if let Some(acc_id) = self.selected_account_id.clone() {
                                let _ = self.worker.cmd_tx.send(AppCommand::SelectChat {
                                    account_id: acc_id,
                                    chat_id: chat.chat_id.clone(),
                                });
                            }
                        }
                    }
                });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some((sess, qr_raw)) = self.qr_display.clone() {
                ui.group(|ui| {
                    ui.strong(format!("Pairing QR untuk sesi '{sess}' (hanya di memori, FR-005)"));
                    ui.monospace(qr_raw);
                    if ui.button("Tutup QR").clicked() {
                        self.qr_display = None;
                    }
                });
            }

            if !self.search_results.is_empty() {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong(format!(
                            "Hasil Pencarian Lokal ({} pesan)",
                            self.search_results.len()
                        ));
                        if ui.small_button("Bersihkan").clicked() {
                            self.search_results.clear();
                        }
                    });
                    for m in &self.search_results {
                        ui.label(format!("[{}] {}", m.chat_id, m.body));
                    }
                });
            }

            let Some(chat_id) = self.selected_chat_id.clone() else {
                ui.centered_and_justified(|ui| {
                    ui.label("Pilih akun dan chat di panel kiri untuk melihat percakapan.");
                });
                return;
            };

            ui.strong(format!("Percakapan: {chat_id}"));

            let available_h = (ui.available_height() - 95.0).max(120.0);
            egui::ScrollArea::vertical()
                .max_height(available_h)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for msg in &self.messages {
                        let prefix = match msg.direction {
                            MessageDirection::Outbound => "Anda",
                            MessageDirection::Inbound => "Kontak",
                        };
                        let mut text = if msg.is_revoked {
                            "[Pesan ditarik]".to_string()
                        } else {
                            msg.body.clone()
                        };
                        if msg.is_edited {
                            text.push_str(" (diedit)");
                        }
                        // Plain-text rendering guarantees XSS payloads like <script> stay literal.
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(format!("{prefix}:"));
                            ui.label(text);
                        });
                    }
                });

            if self.ambiguous_send_warning {
                ui.colored_label(
                    egui::Color32::from_rgb(230, 180, 60),
                    "Status kirim tidak pasti (timeout). Periksa apakah pesan sudah terkirim sebelum mengirim ulang (FR-008).",
                );
            }

            let is_read_only = self.current_account().map(|a| a.read_only).unwrap_or(false);
            if is_read_only {
                ui.colored_label(
                    egui::Color32::from_rgb(200, 160, 70),
                    "Mode baca-saja: API key tidak memiliki izin 'send' (FR-022).",
                );
            } else {
                ui.horizontal(|ui| {
                    let edit = ui.add_enabled(
                        !self.sending_in_flight,
                        egui::TextEdit::singleline(&mut self.composer_text)
                            .hint_text("Tulis pesan (batas 10 pesan/menit per akun, FR-023)...")
                            .desired_width(ui.available_width() - 90.0),
                    );
                    let enter_send = edit.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let btn_send = ui
                        .add_enabled(!self.sending_in_flight, egui::Button::new("Kirim"))
                        .clicked();

                    if enter_send || btn_send {
                        self.trigger_send();
                    }
                });
            }
        });

        self.render_modals(ctx);
    }
}

impl WahaDeskApp {
    fn render_modals(&mut self, ctx: &egui::Context) {
        match self.modal {
            ActiveModal::None => {}
            ActiveModal::AddInstance => {
                egui::Window::new("Tambah Instance WAHA (FR-001 / FR-002)")
                    .collapsible(false)
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Mode:");
                            ui.radio_value(&mut self.form_kind, ConnectionKind::Local, "Local (Loopback)");
                            ui.radio_value(&mut self.form_kind, ConnectionKind::Remote, "Remote (HTTPS)");
                        });
                        ui.horizontal(|ui| {
                            ui.label("Nama:");
                            ui.text_edit_singleline(&mut self.form_name);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Base URL:");
                            ui.text_edit_singleline(&mut self.form_url);
                        });
                        ui.horizontal(|ui| {
                            ui.label("API Key:");
                            ui.add(egui::TextEdit::singleline(&mut self.form_api_key).password(true));
                        });
                        if self.form_kind == ConnectionKind::Remote {
                            ui.horizontal(|ui| {
                                ui.label("CA PEM (opsional):");
                                ui.text_edit_singleline(&mut self.form_ca_path);
                            });
                        }

                        if let Some(ref res) = self.last_test_result {
                            ui.label(format!("Hasil uji: {}", res.label()));
                        }

                        ui.horizontal(|ui| {
                            if ui.button("Uji Koneksi").clicked() {
                                let _ = self.worker.cmd_tx.send(AppCommand::TestConnection {
                                    base_url: self.form_url.clone(),
                                    kind: self.form_kind,
                                    api_key: self.form_api_key.clone(),
                                    custom_ca_pem_path: Some(self.form_ca_path.clone()),
                                });
                            }
                            if ui.button("Simpan ke Keyring").clicked() {
                                let _ = self.worker.cmd_tx.send(AppCommand::SaveInstance {
                                    name: self.form_name.clone(),
                                    base_url: self.form_url.clone(),
                                    kind: self.form_kind,
                                    api_key: self.form_api_key.clone(),
                                    custom_ca_pem_path: Some(self.form_ca_path.clone()),
                                });
                            }
                            if ui.button("Batal").clicked() {
                                self.form_api_key.clear();
                                self.modal = ActiveModal::None;
                            }
                        });
                    });
            }
            ActiveModal::LocalWizard => {
                egui::Window::new("Wizard Onboarding WAHA Local (FR-019)")
                    .collapsible(false)
                    .show(ctx, |ui| {
                        ui.label("1. Salin deploy/local/.env.example menjadi deploy/local/.env dan isi WAHA_API_KEY (sha512:...) serta password Dashboard & Swagger.");
                        ui.label("2. Jalankan WAHA 2026.10.1 yang terikat ke 127.0.0.1:");
                        ui.monospace("cd deploy/local && docker compose up -d");
                        ui.label("3. Gunakan http://127.0.0.1:3000 (jangan pakai 'localhost') pada formulir Tambah Instance.");
                        if ui.button("Tutup").clicked() {
                            self.modal = ActiveModal::None;
                        }
                    });
            }
            ActiveModal::Settings => {
                egui::Window::new("Pengaturan, Privasi & Log Keamanan")
                    .collapsible(false)
                    .show(ctx, |ui| {
                        ui.label("Catatan Privasi (ADR-05): Cache SQLite lokal tidak dienkripsi di tingkat aplikasi; keamanan disk mengandalkan enkripsi disk OS.");
                        ui.horizontal(|ui| {
                            ui.label("Autentikasi WebSocket (S3):");
                            ui.radio_value(&mut self.ws_auth_mode, WsAuthMode::Header, "Header X-Api-Key (Disarankan)");
                            ui.radio_value(&mut self.ws_auth_mode, WsAuthMode::QueryParam, "Query x-api-key (Fallback)");
                        });
                        ui.horizontal(|ui| {
                            ui.label("Retensi cache (hari):");
                            ui.add(egui::DragValue::new(&mut self.retention_days).range(1..=365));
                            if ui.button("Terapkan").clicked() {
                                let _ = self
                                    .worker
                                    .cmd_tx
                                    .send(AppCommand::UpdateRetentionDays(self.retention_days));
                            }
                        });
                        ui.add_space(6.0);
                        ui.strong("Log Kejadian Keamanan Tersanitasi (FR-018)");
                        egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                            if self.security_events.is_empty() {
                                ui.label("Belum ada kejadian keamanan tercatat.");
                            } else {
                                for ev in &self.security_events {
                                    ui.label(format!(
                                        "[{}] {} — {} ({})",
                                        ev.created_at.format("%Y-%m-%d %H:%M"),
                                        ev.event_type,
                                        ev.outcome,
                                        ev.metadata_redacted
                                    ));
                                }
                            }
                        });
                        if ui.button("Tutup").clicked() {
                            self.modal = ActiveModal::None;
                        }
                    });
            }
            ActiveModal::ConfirmWipeAll => {
                egui::Window::new("Konfirmasi Putuskan & Hapus Semua Data (FR-017)")
                    .collapsible(false)
                    .show(ctx, |ui| {
                        ui.label("Tindakan ini akan menghapus seluruh cache pesan lokal, metadata akun, dan API key di OS Keyring.");
                        ui.label("Data sesi di server WAHA tetap perlu dicabut secara terpisah.");
                        ui.horizontal(|ui| {
                            if ui.button("Ya, Hapus Semua Data Lokal").clicked() {
                                for inst in self.instances.clone() {
                                    let _ = self.worker.cmd_tx.send(AppCommand::WipeInstance {
                                        instance_id: inst.id,
                                    });
                                }
                                if self.instances.is_empty() {
                                    if let Some(acc_id) = self.selected_account_id.clone() {
                                        let _ = self.worker.cmd_tx.send(AppCommand::WipeAccount {
                                            account_id: acc_id,
                                        });
                                    }
                                    self.modal = ActiveModal::None;
                                }
                            }
                            if ui.button("Batal").clicked() {
                                self.modal = ActiveModal::None;
                            }
                        });
                    });
            }
        }
    }
}
