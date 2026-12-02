mod embedded_engine;
mod worker;

use chrono::{Local, TimeZone};
use directories::ProjectDirs;
use eframe::egui;
use qrcode::{Color as QrColor, QrCode};
use std::collections::HashMap;
use std::path::PathBuf;
use wahadesk_core::{
    Account, Chat, ConnectionKind, ConnectionTestResult, Message, MessageDirection, SecurityEvent,
    WahaInstance,
};
use wahadesk_storage::DEFAULT_RETENTION_DAYS;
use wahadesk_waha_client::{SendOutcome, WsAuthMode};
use worker::{spawn_worker, AppCommand, AppEvent, WorkerHandle, WsConnectionState};

// WhatsApp Dark Mode palette
const BG_SIDEBAR: egui::Color32 = egui::Color32::from_rgb(17, 27, 33); // #111b21
const BG_CHAT_CANVAS: egui::Color32 = egui::Color32::from_rgb(11, 20, 26); // #0b141a
const BG_HEADER: egui::Color32 = egui::Color32::from_rgb(32, 44, 51); // #202c33
const BG_CHAT_SELECTED: egui::Color32 = egui::Color32::from_rgb(42, 57, 66); // #2a3942
const BG_BUBBLE_OUT: egui::Color32 = egui::Color32::from_rgb(0, 92, 75); // #005c4b
const BG_BUBBLE_IN: egui::Color32 = egui::Color32::from_rgb(32, 44, 51); // #202c33
const ACCENT_GREEN: egui::Color32 = egui::Color32::from_rgb(0, 168, 132); // #00a884
const TEXT_PRIMARY: egui::Color32 = egui::Color32::from_rgb(233, 237, 239); // #e9edef
const TEXT_MUTED: egui::Color32 = egui::Color32::from_rgb(134, 150, 160); // #8696a0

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
            .with_inner_size([1240.0, 780.0])
            .with_min_inner_size([860.0, 560.0])
            .with_title("WahaDesk"),
        ..Default::default()
    };

    eframe::run_native(
        "WahaDesk",
        options,
        Box::new(move |cc| {
            apply_whatsapp_dark_theme(&cc.egui_ctx);
            Ok(Box::new(WahaDeskApp::new(cc.egui_ctx.clone(), db_path)))
        }),
    )
}

fn apply_whatsapp_dark_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_CHAT_CANVAS;
    visuals.window_fill = BG_SIDEBAR;
    visuals.extreme_bg_color = BG_HEADER;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.widgets.noninteractive.bg_fill = BG_HEADER;
    visuals.widgets.inactive.bg_fill = BG_HEADER;
    visuals.widgets.hovered.bg_fill = BG_CHAT_SELECTED;
    visuals.widgets.active.bg_fill = ACCENT_GREEN;
    visuals.selection.bg_fill = egui::Color32::from_rgba_unmultiplied(0, 168, 132, 90);
    ctx.set_visuals(visuals);
}

fn default_db_path() -> PathBuf {
    if let Some(dirs) = ProjectDirs::from("io", "wahadesk", "WahaDesk") {
        dirs.data_local_dir().join("cache.db")
    } else {
        PathBuf::from("wahadesk-cache.db")
    }
}

/// Renders a QR payload strictly in-memory into an egui texture (FR-005).
fn build_qr_texture(ctx: &egui::Context, qr_raw: &str) -> Option<egui::TextureHandle> {
    let code = QrCode::new(qr_raw.as_bytes()).ok()?;
    let width = code.width();
    let quiet = 4usize;
    let scale = 6usize;
    let total = (width + quiet * 2) * scale;

    let mut pixels = vec![egui::Color32::WHITE; total * total];
    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == QrColor::Dark {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = (x + quiet) * scale + dx;
                        let py = (y + quiet) * scale + dy;
                        pixels[py * total + px] = egui::Color32::BLACK;
                    }
                }
            }
        }
    }

    let image = egui::ColorImage {
        size: [total, total],
        pixels,
    };
    Some(ctx.load_texture("wahadesk_qr_visual", image, egui::TextureOptions::NEAREST))
}

fn format_short_time(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    let Some(dt) = Local.timestamp_opt(ts, 0).single() else {
        return String::new();
    };
    let now = Local::now();
    if dt.date_naive() == now.date_naive() {
        dt.format("%H:%M").to_string()
    } else if (now.date_naive() - dt.date_naive()).num_days() == 1 {
        "Kemarin".to_string()
    } else {
        dt.format("%d/%m/%y").to_string()
    }
}

fn avatar_color(seed: &str) -> egui::Color32 {
    const PALETTE: [egui::Color32; 6] = [
        egui::Color32::from_rgb(0, 128, 105),
        egui::Color32::from_rgb(42, 117, 179),
        egui::Color32::from_rgb(138, 79, 158),
        egui::Color32::from_rgb(186, 104, 60),
        egui::Color32::from_rgb(56, 142, 142),
        egui::Color32::from_rgb(120, 110, 180),
    ];
    let hash = seed.bytes().fold(0usize, |acc, b| acc.wrapping_add(b as usize));
    PALETTE[hash % PALETTE.len()]
}

fn initials_from_name(name: &str) -> String {
    let clean = name.split('@').next().unwrap_or(name).trim();
    let words: Vec<&str> = clean.split_whitespace().collect();
    if words.len() >= 2 {
        let a = words[0].chars().next().unwrap_or('?');
        let b = words[1].chars().next().unwrap_or(' ');
        format!("{a}{b}").to_uppercase()
    } else {
        clean.chars().take(2).collect::<String>().to_uppercase()
    }
}

fn draw_avatar(ui: &mut egui::Ui, name: &str, radius: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(radius * 2.0, radius * 2.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.circle_filled(rect.center(), radius, avatar_color(name));
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        initials_from_name(name),
        egui::FontId::proportional(radius * 0.78),
        egui::Color32::WHITE,
    );
}

fn truncate_preview(s: &str, max_chars: usize) -> String {
    let single_line = s.replace('\n', " ");
    let mut chars = single_line.chars();
    let out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{out}...")
    } else {
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveModal {
    None,
    Settings,
    ConfirmWipeAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChatFilter {
    All,
    Unread,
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
    chat_filter: ChatFilter,
    show_new_chat: bool,
    new_chat_phone: String,
    search_query: String,
    search_results: Vec<Message>,
    composer_text: String,
    sending_in_flight: bool,
    ambiguous_send_warning: bool,

    // In-memory visual QR code (never written to disk or logs)
    qr_session: Option<String>,
    qr_texture: Option<egui::TextureHandle>,

    // Remote WAHA form inside Settings (API key cleared immediately after save)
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
            chat_filter: ChatFilter::All,
            show_new_chat: false,
            new_chat_phone: String::new(),
            search_query: String::new(),
            search_results: Vec::new(),
            composer_text: String::new(),
            sending_in_flight: false,
            ambiguous_send_warning: false,
            qr_session: None,
            qr_texture: None,
            form_name: "WAHA Remote".into(),
            form_url: "https://waha.example.com".into(),
            form_kind: ConnectionKind::Remote,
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

    fn drain_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.worker.evt_rx.try_recv() {
            match ev {
                AppEvent::LoadedState {
                    instances,
                    accounts,
                    retention_days,
                    auto_select_account,
                } => {
                    self.instances = instances;
                    self.accounts = accounts;
                    self.retention_days = retention_days;
                    if self.selected_account_id.is_none() {
                        self.selected_account_id = auto_select_account;
                    }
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
                    self.qr_session = Some(session_name);
                    self.qr_texture = build_qr_texture(ctx, &qr_raw);
                }
                AppEvent::QrCleared => {
                    self.qr_session = None;
                    self.qr_texture = None;
                }
                AppEvent::ChatsLoaded {
                    account_id, chats, ..
                } => {
                    if self.selected_account_id.is_none()
                        || self.selected_account_id.as_deref() == Some(account_id.as_str())
                    {
                        self.selected_account_id = Some(account_id);
                        self.chats = chats;
                    }
                }
                AppEvent::MessagesLoaded {
                    account_id,
                    chat_id,
                    messages,
                    ..
                } => {
                    if self.selected_account_id.as_deref() == Some(account_id.as_str()) {
                        self.selected_chat_id = Some(chat_id);
                        self.messages = messages;
                    }
                }
                AppEvent::IncomingMessage {
                    account_id,
                    chat_id,
                    message,
                } => {
                    if self.selected_account_id.as_deref() == Some(account_id.as_str()) {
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
                        self.chats.sort_by(|a, b| {
                            b.last_message_ts
                                .unwrap_or(0)
                                .cmp(&a.last_message_ts.unwrap_or(0))
                        });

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

    fn current_chat(&self) -> Option<&Chat> {
        let id = self.selected_chat_id.as_deref()?;
        self.chats.iter().find(|c| c.chat_id == id)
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
        self.drain_events(ctx);

        if let Some(err) = self.banner_error.clone() {
            egui::TopBottomPanel::top("error_banner")
                .frame(egui::Frame::new().fill(egui::Color32::from_rgb(75, 25, 25)).inner_margin(6.0))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(egui::Color32::from_rgb(255, 160, 160), format!("Galat: {err}"));
                        if ui.small_button("Tutup").clicked() {
                            self.banner_error = None;
                        }
                    });
                });
        }

        if let Some(info) = self.banner_info.clone() {
            egui::TopBottomPanel::top("info_banner")
                .frame(egui::Frame::new().fill(egui::Color32::from_rgb(16, 60, 48)).inner_margin(6.0))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(egui::Color32::from_rgb(150, 240, 200), info);
                        if ui.small_button("Tutup").clicked() {
                            self.banner_info = None;
                        }
                    });
                });
        }

        // Left Sidebar — WhatsApp Dark Mode
        egui::SidePanel::left("whatsapp_sidebar")
            .resizable(true)
            .default_width(350.0)
            .min_width(290.0)
            .frame(egui::Frame::new().fill(BG_SIDEBAR).inner_margin(10.0))
            .show(ctx, |ui| {
                // Sidebar Top Bar: Chats title + New Chat + Settings
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Chats")
                            .size(22.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Pengaturan").clicked() {
                            self.last_test_result = None;
                            let _ = self.worker.cmd_tx.send(AppCommand::LoadSecurityEvents);
                            self.modal = ActiveModal::Settings;
                        }
                        let new_btn = egui::Button::new(
                            egui::RichText::new("+ Baru").color(egui::Color32::WHITE).strong(),
                        )
                        .fill(ACCENT_GREEN);
                        if ui.add(new_btn).clicked() {
                            self.show_new_chat = !self.show_new_chat;
                        }
                    });
                });

                // Account strip (Embedded + Remote accounts)
                if !self.accounts.is_empty() {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for acc in self.accounts.clone() {
                            let selected =
                                self.selected_account_id.as_deref() == Some(acc.id.as_str());
                            let ws_ok = matches!(
                                self.ws_states.get(&acc.instance_id),
                                Some(WsConnectionState::Connected)
                            );
                            let dot = if ws_ok && acc.status == "WORKING" {
                                "● "
                            } else {
                                "○ "
                            };
                            let label = format!(
                                "{dot}{} [{}]",
                                acc.display_name.as_deref().unwrap_or(&acc.session_name),
                                acc.status
                            );
                            let text = if selected {
                                egui::RichText::new(label).color(ACCENT_GREEN).strong()
                            } else {
                                egui::RichText::new(label).color(TEXT_MUTED)
                            };
                            if ui.selectable_label(selected, text).clicked() {
                                self.selected_account_id = Some(acc.id.clone());
                                self.selected_chat_id = None;
                                self.messages.clear();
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
                        }
                    });
                }

                // New Chat inline box
                if self.show_new_chat {
                    ui.add_space(6.0);
                    egui::Frame::new()
                        .fill(BG_HEADER)
                        .corner_radius(8.0)
                        .inner_margin(6.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut self.new_chat_phone)
                                        .hint_text("Nomor WA (mis. 62812...)")
                                        .desired_width(ui.available_width() - 60.0),
                                );
                                let enter = resp.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                if (enter || ui.button("Buka").clicked())
                                    && !self.new_chat_phone.trim().is_empty()
                                {
                                    if let Some(acc_id) = self.selected_account_id.clone() {
                                        let phone = self.new_chat_phone.clone();
                                        self.new_chat_phone.clear();
                                        self.show_new_chat = false;
                                        let _ = self.worker.cmd_tx.send(AppCommand::StartNewChat {
                                            account_id: acc_id,
                                            phone_or_jid: phone,
                                        });
                                    }
                                }
                            });
                        });
                }

                // Rounded Search Bar
                ui.add_space(8.0);
                egui::Frame::new()
                    .fill(BG_HEADER)
                    .corner_radius(18.0)
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.search_query)
                                    .frame(false)
                                    .hint_text("Cari chat atau pesan (Enter)...")
                                    .desired_width(ui.available_width() - 36.0),
                            );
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
                            if !self.search_query.is_empty() && ui.small_button("x").clicked() {
                                self.search_query.clear();
                                self.search_results.clear();
                            }
                        });
                    });

                // Filter Pills: All | Unread
                ui.add_space(8.0);
                let unread_chats = self.chats.iter().filter(|c| c.unread_count > 0).count();
                ui.horizontal(|ui| {
                    let all_btn = egui::Button::new(
                        egui::RichText::new("All").color(if self.chat_filter == ChatFilter::All {
                            egui::Color32::WHITE
                        } else {
                            TEXT_MUTED
                        }),
                    )
                    .corner_radius(14.0)
                    .fill(if self.chat_filter == ChatFilter::All {
                        egui::Color32::from_rgb(10, 51, 44)
                    } else {
                        BG_HEADER
                    });
                    if ui.add(all_btn).clicked() {
                        self.chat_filter = ChatFilter::All;
                    }

                    let unread_label = if unread_chats > 0 {
                        format!("Unread {unread_chats}")
                    } else {
                        "Unread".to_string()
                    };
                    let unread_btn = egui::Button::new(egui::RichText::new(unread_label).color(
                        if self.chat_filter == ChatFilter::Unread {
                            egui::Color32::WHITE
                        } else {
                            TEXT_MUTED
                        },
                    ))
                    .corner_radius(14.0)
                    .fill(if self.chat_filter == ChatFilter::Unread {
                        egui::Color32::from_rgb(10, 51, 44)
                    } else {
                        BG_HEADER
                    });
                    if ui.add(unread_btn).clicked() {
                        self.chat_filter = ChatFilter::Unread;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Segarkan").clicked() {
                            if let Some(acc_id) = self.selected_account_id.clone() {
                                let _ = self.worker.cmd_tx.send(AppCommand::SelectAccount {
                                    account_id: acc_id,
                                });
                            }
                        }
                    });
                });

                ui.add_space(6.0);

                // Chat List Cards
                let q_lower = self.search_query.trim().to_ascii_lowercase();
                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        let visible_chats: Vec<Chat> = self
                            .chats
                            .iter()
                            .filter(|c| {
                                if self.chat_filter == ChatFilter::Unread && c.unread_count <= 0 {
                                    return false;
                                }
                                if !q_lower.is_empty() {
                                    let in_name = c.name.to_ascii_lowercase().contains(&q_lower);
                                    let in_prev = c
                                        .last_message_preview
                                        .as_deref()
                                        .unwrap_or("")
                                        .to_ascii_lowercase()
                                        .contains(&q_lower);
                                    return in_name || in_prev;
                                }
                                true
                            })
                            .cloned()
                            .collect();

                        if visible_chats.is_empty() {
                            ui.add_space(20.0);
                            ui.centered_and_justified(|ui| {
                                ui.colored_label(
                                    TEXT_MUTED,
                                    "Belum ada chat. Scan QR atau klik 'Segarkan'.",
                                );
                            });
                        }

                        for chat in visible_chats {
                            let is_selected =
                                self.selected_chat_id.as_deref() == Some(chat.chat_id.as_str());
                            let card_fill = if is_selected {
                                BG_CHAT_SELECTED
                            } else {
                                egui::Color32::TRANSPARENT
                            };

                            let resp = egui::Frame::new()
                                .fill(card_fill)
                                .corner_radius(8.0)
                                .inner_margin(egui::Margin::symmetric(8, 7))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        draw_avatar(ui, &chat.name, 20.0);
                                        ui.add_space(4.0);
                                        ui.vertical(|ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new(truncate_preview(&chat.name, 24))
                                                        .size(14.5)
                                                        .strong()
                                                        .color(TEXT_PRIMARY),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        let ts_str = format_short_time(
                                                            chat.last_message_ts.unwrap_or(0),
                                                        );
                                                        let ts_color = if chat.unread_count > 0 {
                                                            ACCENT_GREEN
                                                        } else {
                                                            TEXT_MUTED
                                                        };
                                                        ui.label(
                                                            egui::RichText::new(ts_str)
                                                                .size(11.0)
                                                                .color(ts_color),
                                                        );
                                                    },
                                                );
                                            });
                                            ui.horizontal(|ui| {
                                                let prev = chat
                                                    .last_message_preview
                                                    .as_deref()
                                                    .unwrap_or("");
                                                ui.label(
                                                    egui::RichText::new(truncate_preview(prev, 32))
                                                        .size(12.5)
                                                        .color(TEXT_MUTED),
                                                );
                                                if chat.unread_count > 0 {
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            egui::Frame::new()
                                                                .fill(ACCENT_GREEN)
                                                                .corner_radius(10.0)
                                                                .inner_margin(
                                                                    egui::Margin::symmetric(6, 1),
                                                                )
                                                                .show(ui, |ui| {
                                                                    ui.label(
                                                                        egui::RichText::new(
                                                                            chat.unread_count
                                                                                .to_string(),
                                                                        )
                                                                        .size(11.0)
                                                                        .strong()
                                                                        .color(BG_SIDEBAR),
                                                                    );
                                                                });
                                                        },
                                                    );
                                                }
                                            });
                                        });
                                    });
                                })
                                .response
                                .interact(egui::Sense::click());

                            if resp.clicked() {
                                self.selected_chat_id = Some(chat.chat_id.clone());
                                if let Some(c) =
                                    self.chats.iter_mut().find(|c| c.chat_id == chat.chat_id)
                                {
                                    c.unread_count = 0;
                                }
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

        // Right Main Panel — QR Pairing or WhatsApp Conversation View
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_CHAT_CANVAS).inner_margin(0.0))
            .show(ctx, |ui| {
                if let Some(tex) = self.qr_texture.clone() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(40.0);
                        ui.label(
                            egui::RichText::new("Tautkan WhatsApp dengan Kode QR")
                                .size(22.0)
                                .strong()
                                .color(TEXT_PRIMARY),
                        );
                        ui.add_space(10.0);
                        ui.colored_label(TEXT_MUTED, "1. Buka WhatsApp di ponsel Anda");
                        ui.colored_label(
                            TEXT_MUTED,
                            "2. Ketuk Menu / Pengaturan > Perangkat Tertaut > Tautkan Perangkat",
                        );
                        ui.colored_label(TEXT_MUTED, "3. Arahkan kamera ke kode QR di bawah ini");
                        ui.add_space(16.0);
                        egui::Frame::new()
                            .fill(egui::Color32::WHITE)
                            .corner_radius(12.0)
                            .inner_margin(12.0)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Image::new(&tex)
                                        .fit_to_exact_size(egui::vec2(260.0, 260.0)),
                                );
                            });
                        ui.add_space(14.0);
                        if ui.button("Muat Ulang QR").clicked() {
                            if let Some(acc) = self.current_account().cloned() {
                                let _ = self.worker.cmd_tx.send(AppCommand::FetchQr {
                                    instance_id: acc.instance_id,
                                    session_name: acc.session_name,
                                });
                            }
                        }
                    });
                    return;
                }

                if !self.search_results.is_empty() {
                    egui::Frame::new()
                        .fill(BG_HEADER)
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.strong(format!(
                                    "Hasil Pencarian Lokal ({} pesan)",
                                    self.search_results.len()
                                ));
                                if ui.small_button("Bersihkan").clicked() {
                                    self.search_results.clear();
                                }
                            });
                            for m in self.search_results.iter().take(8) {
                                ui.colored_label(TEXT_MUTED, format!("[{}] {}", m.chat_id, m.body));
                            }
                        });
                }

                let Some(chat_id) = self.selected_chat_id.clone() else {
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new("WahaDesk")
                                    .size(28.0)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.add_space(6.0);
                            ui.colored_label(
                                TEXT_MUTED,
                                "Pilih percakapan di panel kiri atau klik '+ Baru' untuk memulai chat.",
                            );
                        });
                    });
                    return;
                };

                let chat_title = self
                    .current_chat()
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| chat_id.clone());

                // Conversation Top Header
                egui::Frame::new()
                    .fill(BG_HEADER)
                    .inner_margin(egui::Margin::symmetric(16, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            draw_avatar(ui, &chat_title, 18.0);
                            ui.add_space(6.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(&chat_title)
                                        .size(15.5)
                                        .strong()
                                        .color(TEXT_PRIMARY),
                                );
                                ui.label(
                                    egui::RichText::new(&chat_id)
                                        .size(11.5)
                                        .color(TEXT_MUTED),
                                );
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Segarkan Pesan").clicked() {
                                    if let Some(acc_id) = self.selected_account_id.clone() {
                                        let _ = self.worker.cmd_tx.send(AppCommand::SelectChat {
                                            account_id: acc_id,
                                            chat_id: chat_id.clone(),
                                        });
                                    }
                                }
                            });
                        });
                    });

                // Conversation Message Bubbles
                let composer_h = if self.ambiguous_send_warning { 92.0 } else { 64.0 };
                let scroll_h = (ui.available_height() - composer_h).max(120.0);

                egui::ScrollArea::vertical()
                    .max_height(scroll_h)
                    .auto_shrink([false; 2])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.add_space(10.0);
                        let max_bubble_w = (ui.available_width() * 0.68).clamp(240.0, 620.0);

                        for msg in &self.messages {
                            let is_out = msg.direction == MessageDirection::Outbound;
                            let mut text = if msg.is_revoked {
                                "[Pesan ditarik]".to_string()
                            } else {
                                msg.body.clone()
                            };
                            if msg.is_edited {
                                text.push_str(" (diedit)");
                            }
                            let time_str = format_short_time(msg.timestamp);
                            let bubble_fill = if is_out { BG_BUBBLE_OUT } else { BG_BUBBLE_IN };

                            ui.horizontal(|ui| {
                                ui.add_space(16.0);
                                let align = if is_out {
                                    egui::Layout::right_to_left(egui::Align::Min)
                                } else {
                                    egui::Layout::left_to_right(egui::Align::Min)
                                };
                                ui.with_layout(align, |ui| {
                                    ui.add_space(16.0);
                                    egui::Frame::new()
                                        .fill(bubble_fill)
                                        .corner_radius(10.0)
                                        .inner_margin(egui::Margin::symmetric(12, 8))
                                        .show(ui, |ui| {
                                            ui.set_max_width(max_bubble_w);
                                            ui.vertical(|ui| {
                                                // Plain-text rendering keeps XSS payloads literal
                                                ui.label(
                                                    egui::RichText::new(text)
                                                        .size(14.0)
                                                        .color(TEXT_PRIMARY),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Min),
                                                    |ui| {
                                                        let meta = if is_out {
                                                            format!("{time_str} ✓")
                                                        } else {
                                                            time_str
                                                        };
                                                        ui.label(
                                                            egui::RichText::new(meta)
                                                                .size(10.5)
                                                                .color(TEXT_MUTED),
                                                        );
                                                    },
                                                );
                                            });
                                        });
                                });
                            });
                            ui.add_space(4.0);
                        }
                        ui.add_space(8.0);
                    });

                // Bottom Composer Bar
                egui::Frame::new()
                    .fill(BG_HEADER)
                    .inner_margin(egui::Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if self.ambiguous_send_warning {
                            ui.colored_label(
                                egui::Color32::from_rgb(245, 195, 75),
                                "Status kirim tidak pasti (timeout). Periksa dulu sebelum kirim ulang (FR-008).",
                            );
                        }

                        let is_read_only =
                            self.current_account().map(|a| a.read_only).unwrap_or(false);
                        if is_read_only {
                            ui.colored_label(
                                egui::Color32::from_rgb(220, 175, 80),
                                "Mode baca-saja: API key tidak memiliki izin 'send' (FR-022).",
                            );
                        } else {
                            ui.horizontal(|ui| {
                                let edit = ui.add_enabled(
                                    !self.sending_in_flight,
                                    egui::TextEdit::singleline(&mut self.composer_text)
                                        .hint_text("Ketik pesan...")
                                        .desired_width(ui.available_width() - 88.0),
                                );
                                let enter_send = edit.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                let send_btn = egui::Button::new(
                                    egui::RichText::new("Kirim")
                                        .color(egui::Color32::WHITE)
                                        .strong(),
                                )
                                .fill(ACCENT_GREEN)
                                .corner_radius(8.0);
                                let btn_send = ui
                                    .add_enabled(!self.sending_in_flight, send_btn)
                                    .clicked();

                                if enter_send || btn_send {
                                    self.trigger_send();
                                }
                            });
                        }
                    });
            });

        self.render_modals(ctx);
    }
}

impl WahaDeskApp {
    fn render_modals(&mut self, ctx: &egui::Context) {
        match self.modal {
            ActiveModal::None => {}
            ActiveModal::Settings => {
                egui::Window::new("Pengaturan, Remote WAHA & Keamanan")
                    .collapsible(false)
                    .default_width(540.0)
                    .show(ctx, |ui| {
                        ui.strong("Tambah Instance WAHA Remote / Lokal Eksternal");
                        ui.horizontal(|ui| {
                            ui.label("Mode:");
                            ui.radio_value(&mut self.form_kind, ConnectionKind::Remote, "Remote (HTTPS)");
                            ui.radio_value(&mut self.form_kind, ConnectionKind::Local, "Local (Loopback)");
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
                            if ui.button("Simpan Instance ke Keyring").clicked() {
                                let _ = self.worker.cmd_tx.send(AppCommand::SaveInstance {
                                    name: self.form_name.clone(),
                                    base_url: self.form_url.clone(),
                                    kind: self.form_kind,
                                    api_key: self.form_api_key.clone(),
                                    custom_ca_pem_path: Some(self.form_ca_path.clone()),
                                });
                            }
                        });

                        ui.add_space(10.0);
                        ui.strong("Instance Terdaftar");
                        for inst in self.instances.clone() {
                            ui.horizontal(|ui| {
                                ui.label(format!(
                                    "[{}] {} ({})",
                                    inst.kind.as_str().to_uppercase(),
                                    inst.name,
                                    inst.base_url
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
                                        let _ = self.worker.cmd_tx.send(
                                            AppCommand::DisconnectWebSocket {
                                                instance_id: inst.id.clone(),
                                            },
                                        );
                                    }
                                } else if ui.small_button("Sambung WS").clicked() {
                                    let _ = self.worker.cmd_tx.send(AppCommand::ConnectWebSocket {
                                        instance_id: inst.id.clone(),
                                        auth_mode: self.ws_auth_mode,
                                    });
                                }
                            });
                        }

                        ui.add_space(10.0);
                        ui.strong("Privasi & Retensi Cache");
                        ui.label("Cache SQLite lokal mengandalkan enkripsi disk OS (ADR-05).");
                        ui.horizontal(|ui| {
                            ui.label("Auth WebSocket:");
                            ui.radio_value(&mut self.ws_auth_mode, WsAuthMode::Header, "Header X-Api-Key");
                            ui.radio_value(&mut self.ws_auth_mode, WsAuthMode::QueryParam, "Query x-api-key");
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

                        ui.add_space(8.0);
                        ui.strong("Log Kejadian Keamanan Tersanitasi (FR-018)");
                        egui::ScrollArea::vertical().max_height(110.0).show(ui, |ui| {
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

                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if ui
                                .button(
                                    egui::RichText::new("Putuskan & Hapus Semua Data")
                                        .color(egui::Color32::from_rgb(235, 90, 90)),
                                )
                                .clicked()
                            {
                                self.modal = ActiveModal::ConfirmWipeAll;
                            }
                            if ui.button("Tutup").clicked() {
                                self.form_api_key.clear();
                                self.modal = ActiveModal::None;
                            }
                        });
                    });
            }
            ActiveModal::ConfirmWipeAll => {
                egui::Window::new("Konfirmasi Putuskan & Hapus Semua Data (FR-017)")
                    .collapsible(false)
                    .show(ctx, |ui| {
                        ui.label("Tindakan ini akan menghapus seluruh cache pesan lokal, sesi WhatsApp lokal, dan API key di OS Keyring.");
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
