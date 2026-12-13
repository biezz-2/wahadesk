use eframe::egui;
use wahadesk_core::ConnectionKind;
use wahadesk_waha_client::WsAuthMode;

use crate::app_state::WahaDeskApp;
use crate::theme::{ACCENT_GREEN, TEXT_PRIMARY};
use crate::ui::helpers::{
    draw_avatar, BG_CHAT_CANVAS, BG_CHAT_SELECTED, BG_HEADER, BG_SIDEBAR, TEXT_MUTED,
};
use crate::ui::{NavTab, SettingsSection};
use crate::worker::AppCommand;

impl WahaDeskApp {
    pub(crate) fn render_settings_view(&mut self, ctx: &egui::Context) {
        let profile_name = self
            .current_account()
            .and_then(|a| a.display_name.clone())
            .unwrap_or_else(|| "WahaDesk User".to_string());

        // Left Settings List (matching WhatsApp Desktop screenshot)
        egui::SidePanel::left("settings_sidebar")
            .resizable(true)
            .default_width(crate::ui::responsive::sidebar_width(ctx).min(320.0))
            .min_width(240.0)
            .max_width(crate::ui::responsive::sidebar_width(ctx))
            .frame(egui::Frame::new().fill(BG_SIDEBAR).inner_margin(14.0))
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(&profile_name)
                        .size(18.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(8.0);
                egui::Frame::new()
                    .fill(BG_HEADER)
                    .corner_radius(16.0)
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings_search)
                                .frame(false)
                                .hint_text("Cari pengaturan...")
                                .desired_width(ui.available_width()),
                        );
                    });

                ui.add_space(14.0);
                ui.vertical_centered(|ui| {
                    draw_avatar(ui, &profile_name, 34.0);
                });
                ui.add_space(14.0);

                let items: &[(SettingsSection, &str, &str)] = &[
                    (
                        SettingsSection::General,
                        "General",
                        "Folder media & penyimpanan",
                    ),
                    (
                        SettingsSection::AccountsAndDevices,
                        "Accounts & Devices",
                        "Multi-akun WhatsApp & WAHA Remote",
                    ),
                    (
                        SettingsSection::Profile,
                        "Profile",
                        "Nama, JID akun & status",
                    ),
                    (
                        SettingsSection::Privacy,
                        "Privacy & Security",
                        "Retensi cache, rate limit, log keamanan",
                    ),
                    (
                        SettingsSection::Assistant,
                        "Asisten AI",
                        "Penyedia, alat, privasi & MCP (eksperimental)",
                    ),
                    (
                        SettingsSection::Chats,
                        "Chats",
                        "Auto-download media",
                    ),
                    (
                        SettingsSection::VoiceAndAudio,
                        "Voice & Audio",
                        "Mikrofon voice note & pemutar",
                    ),
                    (
                        SettingsSection::Notifications,
                        "Notifications",
                        "Preview pesan & notifikasi",
                    ),
                    (
                        SettingsSection::Shortcuts,
                        "Keyboard Shortcuts",
                        "Pintasan cepat aplikasi",
                    ),
                    (
                        SettingsSection::Logout,
                        "Log out",
                        "Putuskan akun atau hapus data lokal",
                    ),
                ];

                let q = self.settings_search.trim().to_ascii_lowercase();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for &(sec, title, subtitle) in items {
                        if !q.is_empty()
                            && !title.to_ascii_lowercase().contains(&q)
                            && !subtitle.to_ascii_lowercase().contains(&q)
                        {
                            continue;
                        }
                        let selected = self.settings_section == sec;
                        let fill = if selected {
                            BG_CHAT_SELECTED
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        let title_color = if sec == SettingsSection::Logout {
                            egui::Color32::from_rgb(240, 95, 95)
                        } else {
                            TEXT_PRIMARY
                        };
                        let resp = egui::Frame::new()
                            .fill(fill)
                            .corner_radius(8.0)
                            .inner_margin(egui::Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.vertical(|ui| {
                                    ui.label(
                                        egui::RichText::new(title)
                                            .size(14.5)
                                            .strong()
                                            .color(title_color),
                                    );
                                    ui.label(
                                        egui::RichText::new(subtitle).size(12.0).color(TEXT_MUTED),
                                    );
                                });
                            })
                            .response
                            .interact(egui::Sense::click());
                        if resp.clicked() {
                            self.settings_section = sec;
                            if sec == SettingsSection::Privacy {
                                self.send_cmd(AppCommand::LoadSecurityEvents);
                            }
                        }
                    }
                });
            });

        // Right Settings Detail Pane
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_CHAT_CANVAS).inner_margin(24.0))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| match self.settings_section {
                    SettingsSection::General => {
                        ui.heading("General");
                        ui.add_space(10.0);
                        if ui
                            .checkbox(
                                &mut self.show_assistant_rail_icon,
                                "Tampilkan ikon Asisten WahaDesk di bilah navigasi kiri (F3-08)",
                            )
                            .changed()
                        {
                            self.save_bool_setting(
                                "show_assistant_rail_icon",
                                self.show_assistant_rail_icon,
                            );
                        }
                        ui.add_space(10.0);
                        ui.strong("Lokasi Penyimpanan Media & Stiker (di luar SQLite)");
                        ui.colored_label(
                            TEXT_MUTED,
                            "Foto, dokumen, voice note, dan stiker disimpan berbasis hash SHA-256 (otomatis deduplikasi).",
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.media_dir_input)
                                    .desired_width(380.0),
                            );
                            if ui.button("Pilih Folder...").clicked() {
                                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                    self.media_dir_input = folder.to_string_lossy().to_string();
                                }
                            }
                            if ui.button("Simpan").clicked() {
                                self.send_cmd(AppCommand::UpdateMediaDir(
                                    self.media_dir_input.clone(),
                                ));
                            }
                        });
                    }
                    SettingsSection::AccountsAndDevices => {
                        ui.heading("Accounts & Devices (Multi-Akun + WAHA Remote)");
                        ui.add_space(10.0);

                        // Multi-account add section (H1)
                        egui::Frame::new()
                            .fill(BG_SIDEBAR)
                            .corner_radius(10.0)
                            .inner_margin(14.0)
                            .show(ui, |ui| {
                                ui.strong("Tambah Akun / Tautkan Device WhatsApp Lokal Baru");
                                ui.colored_label(
                                    TEXT_MUTED,
                                    "Hubungkan lebih dari 1 nomor WhatsApp dalam satu jendela. Setiap akun punya sesi & QR sendiri.",
                                );
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label("Nama sesi (huruf/angka/-/_):");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.new_account_name)
                                            .desired_width(160.0),
                                    );
                                    let add_btn = egui::Button::new(
                                        egui::RichText::new("+ Tambah Akun & Tampilkan QR")
                                            .color(egui::Color32::WHITE)
                                            .strong(),
                                    )
                                    .fill(ACCENT_GREEN);
                                    if ui.add(add_btn).clicked()
                                        && !self.new_account_name.trim().is_empty()
                                    {
                                        let name = self.new_account_name.trim().to_string();
                                        self.send_cmd(AppCommand::AddEmbeddedAccount {
                                            session_name: name,
                                        });
                                    }
                                });
                            });

                        ui.add_space(12.0);
                        ui.strong(format!("Akun Tertaut ({})", self.accounts.len()));
                        for acc in self.accounts.clone() {
                            egui::Frame::new()
                                .fill(BG_HEADER)
                                .corner_radius(8.0)
                                .inner_margin(10.0)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        draw_avatar(
                                            ui,
                                            acc.display_name
                                                .as_deref()
                                                .unwrap_or(&acc.session_name),
                                            16.0,
                                        );
                                        ui.vertical(|ui| {
                                            ui.strong(format!(
                                                "{} ({})",
                                                acc.display_name
                                                    .as_deref()
                                                    .unwrap_or(&acc.session_name),
                                                acc.session_name
                                            ));
                                            ui.colored_label(
                                                TEXT_MUTED,
                                                format!(
                                                    "Status: {} | Engine: {} | ID: {}",
                                                    acc.status,
                                                    acc.engine_name.as_deref().unwrap_or("-"),
                                                    acc.me_id.as_deref().unwrap_or("belum tertaut")
                                                ),
                                            );
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.small_button("Logout").clicked() {
                                                    self.confirm_logout_account_id = Some(acc.id.clone());
                                                }
                                                if acc.status == "SCAN_QR_CODE"
                                                    && ui.small_button("Tampilkan QR").clicked()
                                                {
                                                    self.send_cmd(AppCommand::FetchQr {
                                                        instance_id: acc.instance_id.clone(),
                                                        session_name: acc.session_name.clone(),
                                                    });
                                                }
                                                if ui.small_button("Buka Chat").clicked() {
                                                    self.selected_account_id = Some(acc.id.clone());
                                                    if acc.status == "WORKING" {
                                                        self.explicit_qr_mode = false;
                                                        self.qr_texture = None;
                                                        self.qr_session = None;
                                                    }
                                                    self.nav_tab = NavTab::Chats;
                                                    self.send_cmd(AppCommand::SelectAccount {
                                                        account_id: acc.id.clone(),
                                                    });
                                                }
                                            },
                                        );
                                    });
                                });
                            ui.add_space(4.0);
                        }

                        ui.add_space(16.0);
                        // Remote WAHA HTTPS section
                        egui::Frame::new()
                            .fill(BG_SIDEBAR)
                            .corner_radius(10.0)
                            .inner_margin(14.0)
                            .show(ui, |ui| {
                                ui.strong("Tambahkan Server WAHA Remote (HTTPS) / Eksternal");
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label("Mode:");
                                    ui.radio_value(
                                        &mut self.form_kind,
                                        ConnectionKind::Remote,
                                        "Remote (HTTPS)",
                                    );
                                    ui.radio_value(
                                        &mut self.form_kind,
                                        ConnectionKind::Local,
                                        "Local (Loopback)",
                                    );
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
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.form_api_key)
                                            .password(true),
                                    );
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
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    if ui.button("Uji Koneksi").clicked() {
                                        self.send_cmd(AppCommand::TestConnection {
                                            base_url: self.form_url.clone(),
                                            kind: self.form_kind,
                                            api_key: self.form_api_key.clone(),
                                            custom_ca_pem_path: Some(self.form_ca_path.clone()),
                                        });
                                    }
                                    if ui.button("Simpan ke Keyring").clicked() {
                                        self.send_cmd(AppCommand::SaveInstance {
                                            name: self.form_name.clone(),
                                            base_url: self.form_url.clone(),
                                            kind: self.form_kind,
                                            api_key: self.form_api_key.clone(),
                                            custom_ca_pem_path: Some(self.form_ca_path.clone()),
                                        });
                                    }
                                });
                            });
                    }
                    SettingsSection::Profile => {
                        ui.heading("Profile");
                        ui.add_space(10.0);
                        if let Some(acc) = self.current_account() {
                            ui.label(format!(
                                "Nama: {}",
                                acc.display_name.as_deref().unwrap_or(&acc.session_name)
                            ));
                            ui.label(format!("Sesi: {}", acc.session_name));
                            ui.label(format!(
                                "WhatsApp ID: {}",
                                acc.me_id.as_deref().unwrap_or("Belum tertaut")
                            ));
                            ui.label(format!("Status: {}", acc.status));
                            ui.label(format!(
                                "Engine: {}",
                                acc.engine_name.as_deref().unwrap_or("-")
                            ));
                        } else {
                            ui.colored_label(TEXT_MUTED, "Belum ada akun yang dipilih.");
                        }
                    }
                    SettingsSection::Privacy => {
                        ui.heading("Privacy & Security");
                        ui.add_space(10.0);
                        ui.label("Cache SQLite lokal memakai secure_delete = ON, cadangan pra-migrasi, serta hook PRAGMA key siap-SQLCipher (docs/SECURITY_STORAGE.md). API key disimpan eksklusif di Windows Credential Manager (FR-003).");
                        ui.label("Batas kirim anti-ban aktif: maksimal 10 pesan/menit per akun (FR-023).");
                        ui.add_space(10.0);

                        // F11-03: App-level Argon2id PIN Lock Screen
                        egui::Frame::new()
                            .fill(BG_SIDEBAR)
                            .corner_radius(10.0)
                            .inner_margin(14.0)
                            .show(ui, |ui| {
                                ui.strong("Kunci Aplikasi (App Lock — Argon2id PIN, F11-03)");
                                ui.colored_label(
                                    TEXT_MUTED,
                                    "Kunci seluruh jendela WahaDesk saat ditinggalkan. PIN disimpan hanya sebagai hash Argon2id.",
                                );
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    if ui
                                        .checkbox(
                                            &mut self.app_lock_enabled,
                                            "Aktifkan Kunci Aplikasi (Ctrl+L untuk mengunci cepat)",
                                        )
                                        .changed()
                                    {
                                        if self.app_lock_enabled && self.local_pin_hash.is_none() {
                                            self.app_lock_enabled = false;
                                            self.pin_dialog.open = true;
                                            self.banner_info = Some("Buat PIN dulu, lalu aktifkan Kunci Aplikasi.".into());
                                        }
                                        if self.local_pin_hash.is_some() {
                                            self.save_bool_setting("app_lock_enabled", self.app_lock_enabled);
                                        }
                                    }
                                    if ui
                                        .button(if self.local_pin_hash.is_some() {
                                            "Ubah PIN"
                                        } else {
                                            "Buat PIN"
                                        })
                                        .clicked()
                                    {
                                        self.pin_dialog.open = true;
                                    }
                                    if ui
                                        .add_enabled(
                                            self.local_pin_hash.is_some(),
                                            egui::Button::new("Kunci Aplikasi Sekarang"),
                                        )
                                        .clicked()
                                    {
                                        self.app_lock_enabled = true;
                                        self.app_locked = true;
                                        self.app_lock_pin_input.clear();
                                        self.app_lock_error = None;
                                    }
                                });
                            });

                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label("Mode Auth WebSocket:");
                            let ws_before = self.ws_auth_mode;
                            ui.radio_value(
                                &mut self.ws_auth_mode,
                                WsAuthMode::Header,
                                "Header X-Api-Key",
                            );
                            ui.radio_value(
                                &mut self.ws_auth_mode,
                                WsAuthMode::QueryParam,
                                "Query x-api-key",
                            );
                            if self.ws_auth_mode != ws_before {
                                self.send_cmd(AppCommand::SaveSetting { key: "ws_auth_mode".into(), value: match self.ws_auth_mode { WsAuthMode::Header => "header".into(), WsAuthMode::QueryParam => "query".into() } });
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Retensi cache pesan (hari):");
                            ui.add(egui::DragValue::new(&mut self.retention_days).range(1..=365));
                            if ui.button("Terapkan").clicked() {
                                self.send_cmd(AppCommand::UpdateRetentionDays(
                                    self.retention_days,
                                ));
                            }
                        });
                        ui.add_space(12.0);
                        ui.strong("Log Kejadian Keamanan Tersanitasi (FR-018)");
                        if self.security_events.is_empty() {
                            ui.colored_label(TEXT_MUTED, "Belum ada kejadian keamanan tercatat.");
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
                    }
                    SettingsSection::Assistant => {
                        let act = crate::ui::assistant::settings::render_assistant_settings(
                            ui,
                            &mut self.assistant_ui,
                            self.feature_flags.assistant,
                            self.feature_flags.assistant_mcp_server,
                        );
                        self.handle_assistant_settings_action(ctx, act);
                    }
                    SettingsSection::Chats => {
                        ui.heading("Chats");
                        ui.add_space(10.0);
                        if ui.checkbox(
                            &mut self.auto_download_media,
                            "Otomatis unduh & tampilkan gambar/stiker saat chat dibuka",
                        ).changed() { self.save_bool_setting("auto_download_media", self.auto_download_media); }
                        ui.colored_label(
                            TEXT_MUTED,
                            "Dokumen dan voice note tetap diunduh on-demand saat kamu klik tombol Buka/Putar.",
                        );

                        ui.add_space(16.0);
                        ui.heading("Gerak & aksesibilitas");
                        ui.add_space(8.0);
                        ui.label("Animasi antarmuka:");
                        let mut motion = self.motion_preference;
                        ui.radio_value(
                            &mut motion,
                            crate::ui::responsive::MotionPreference::System,
                            "Ikuti sistem",
                        );
                        ui.radio_value(
                            &mut motion,
                            crate::ui::responsive::MotionPreference::Reduced,
                            "Kurangi gerak",
                        );
                        ui.radio_value(
                            &mut motion,
                            crate::ui::responsive::MotionPreference::Full,
                            "Animasi penuh",
                        );
                        if motion != self.motion_preference {
                            self.motion_preference = motion;
                            crate::ui::responsive::set_motion_preference(motion);
                            self.send_cmd(AppCommand::SaveSetting {
                                key: "motion_preference".into(),
                                value: motion.as_setting().into(),
                            });
                        }
                        ui.colored_label(
                            TEXT_MUTED,
                            "Kurangi gerak membuat transisi seketika, indikator mengetik statis, dan status tidak berpindah otomatis.",
                        );
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            ui.label(format!(
                                "Zoom antarmuka: {}%",
                                (self.ui_zoom * 100.0).round() as i32
                            ));
                            let mut new_zoom = None;
                            if ui.button("Perkecil").clicked() {
                                new_zoom = Some(crate::ui::responsive::step_zoom(
                                    self.ui_zoom,
                                    -1,
                                ));
                            }
                            if ui.button("Atur ulang").clicked() {
                                new_zoom = Some(1.0);
                            }
                            if ui.button("Perbesar").clicked() {
                                new_zoom =
                                    Some(crate::ui::responsive::step_zoom(self.ui_zoom, 1));
                            }
                            if let Some(z) = new_zoom {
                                if (z - self.ui_zoom).abs() > f32::EPSILON {
                                    self.ui_zoom = z;
                                    self.send_cmd(AppCommand::SaveSetting {
                                        key: "ui_zoom".into(),
                                        value: z.to_string(),
                                    });
                                }
                            }
                        });
                        ui.colored_label(
                            TEXT_MUTED,
                            "Juga bisa dengan Ctrl + +, Ctrl + -, dan Ctrl + 0.",
                        );
                    }
                    SettingsSection::VoiceAndAudio => {
                        ui.heading("Panggilan, Suara & Perangkat (F10)");
                        ui.add_space(10.0);
                        ui.label("Rekam Voice Note memakai mikrofon default Windows; rekaman diencode ke OGG/Opus (format voice note WhatsApp) dengan durasi dan waveform sebelum dikirim.");
                        ui.add_space(10.0);

                        let is_remote = self.engine_capabilities.remote_waha;
                        if is_remote {
                            ui.colored_label(
                                crate::theme::ACCENT_DANGER,
                                "Mode WAHA Remote aktif: fitur panggilan suara dan video dinonaktifkan secara otomatis (D3/D8).",
                            );
                        } else {
                            if matches!(self.runtime, crate::app_state::AppRuntime::Demo(_)) {
                                ui.colored_label(TEXT_MUTED, "Mode demo: panggilan hanya simulasi lokal berlabel demo.");
                            } else if !self.engine_capabilities.supports_any_calls() {
                                ui.colored_label(crate::theme::ACCENT_DANGER, "Panggilan belum didukung engine; tab/tombol panggilan nonaktif. Toggle hanya menyimpan preferensi.");
                            }
                            let mut changed = false;
                            changed |= ui
                                .checkbox(
                                    &mut self.feature_flags.calls_audio,
                                    "Aktifkan Panggilan Suara 1:1 (hanya bila engine mendukung; default mati)",
                                )
                                .changed();
                            changed |= ui
                                .add_enabled(
                                    self.feature_flags.calls_audio,
                                    egui::Checkbox::new(
                                        &mut self.feature_flags.calls_video,
                                        "Aktifkan Panggilan Video 1:1 (hanya bila engine mendukung)",
                                    ),
                                )
                                .changed();
                            changed |= ui
                                .add_enabled(
                                    self.feature_flags.calls_audio,
                                    egui::Checkbox::new(
                                        &mut self.feature_flags.calls_group,
                                        "Aktifkan Panggilan Grup (eksperimental — F10-08)",
                                    ),
                                )
                                .changed();
                            if changed {
                                if !self.feature_flags.calls_audio {
                                    self.feature_flags.calls_video = false;
                                    self.feature_flags.calls_group = false;
                                }
                                self.save_bool_setting("calls_audio", self.feature_flags.calls_audio);
                                self.save_bool_setting("calls_video", self.feature_flags.calls_video);
                                self.save_bool_setting("calls_group", self.feature_flags.calls_group);
                                self.sync_calls_policy();
                            }
                        }

                        ui.add_space(12.0);
                        crate::ui::calls::devices::render_device_selector(
                            ui,
                            &mut self.calls_ui.machine.devices,
                            &mut self.calls_ui.machine.audio.config,
                            &mut self.calls_ui.machine.video.config,
                        );
                    }
                    SettingsSection::Notifications => {
                        ui.heading("Notifications");
                        ui.add_space(10.0);
                        ui.label(
                            "Toast Windows untuk pesan masuk saat jendela tidak fokus atau diminimize. Klik toast membuka chat terkait. Chat yang disenyapkan tidak memunculkan toast; chat terkunci PIN dan aplikasi terkunci hanya menampilkan pemberitahuan generik tanpa nama/isi.",
                        );
                        ui.add_space(8.0);
                        if ui
                            .checkbox(
                                &mut self.desktop_notifications,
                                "Aktifkan notifikasi desktop",
                            )
                            .changed()
                        {
                            self.save_bool_setting(
                                "desktop_notifications",
                                self.desktop_notifications,
                            );
                        }
                        if ui
                            .add_enabled(
                                self.desktop_notifications,
                                egui::Checkbox::new(
                                    &mut self.hide_notif_preview,
                                    "Samarkan preview isi pesan untuk privasi (FR-014)",
                                ),
                            )
                            .changed()
                        {
                            self.save_bool_setting(
                                "hide_notif_preview",
                                self.hide_notif_preview,
                            );
                        }
                        ui.add_space(8.0);
                        if ui
                            .add_enabled(
                                self.desktop_notifications,
                                egui::Button::new("Kirim notifikasi uji"),
                            )
                            .clicked()
                        {
                            if self.is_demo() {
                                self.banner_info = Some(
                                    "Mode demo: notifikasi uji tidak dikirim ke desktop.".into(),
                                );
                            } else {
                                self.send_cmd(
                                    AppCommand::SendTestNotification,
                                );
                            }
                        }
                        if let Some(err) = &self.notif_status {
                            ui.add_space(8.0);
                            ui.colored_label(
                                crate::theme::ACCENT_DANGER,
                                format!("Notifikasi desktop gagal: {err}"),
                            );
                            ui.colored_label(
                                TEXT_MUTED,
                                "Periksa izin notifikasi Windows untuk WahaDesk (Pengaturan Windows > Sistem > Pemberitahuan).",
                            );
                        }
                    }
                    SettingsSection::Shortcuts => {
                        ui.heading("Keyboard Shortcuts & Aksesibilitas (F11-02)");
                        ui.add_space(10.0);
                        ui.label("• Ctrl + F — Buka pencarian pesan pada chat aktif (atau fokus pencarian sidebar)");
                        ui.label("• Alt + Panah Atas / Bawah — Pindah ke obrolan sebelumnya / berikutnya");
                        ui.label("• Ctrl + L — Kunci jendela aplikasi segera (bila PIN sudah dibuat)");
                        ui.label("• Esc — Tutup dialog, popover, kalender, mode pilih pesan, atau panel kanan");
                        ui.label("• Enter — Kirim pesan / jalankan pencarian");
                        ui.label("• Shift + Enter — Baris baru di kotak pesan");
                    }
                    SettingsSection::Logout => {
                        ui.heading("Log out & Hapus Data Lokal");
                        ui.add_space(10.0);
                        if let Some(acc) = self.current_account().cloned() {
                            if ui
                                .button(format!("Logout Akun '{}'", acc.session_name))
                                .clicked()
                            {
                                self.confirm_logout_account_id = Some(acc.id.clone());
                            }
                        }
                        ui.add_space(10.0);
                        if ui
                            .button(
                                egui::RichText::new("Putuskan & Hapus Semua Data Lokal (FR-017)")
                                    .color(egui::Color32::from_rgb(240, 95, 95)),
                            )
                            .clicked()
                        {
                            self.confirm_wipe_all = true;
                        }
                    }
                });
            });
    }
}
