use crate::theme::*;
use crate::ui::assistant::{AssistantSettingsSubtab, AssistantUiState};
use eframe::egui;
use wahadesk_assistant::{all_tool_specs, ProviderKind, ScopeKind, ToolCategory, ToolMode};

pub enum AssistantSettingsAction {
    None,
    ToggleAssistantEnabled(bool),
    SaveProviderConfig,
    TestProviderConnection,
    SetToolMode { tool_name: String, mode: ToolMode },
    ToggleMcpServer(bool),
    ExportAuditLog,
    ClearAuditLog,
    DisableAndClearHistory,
}

/// L18, L19, L20 & F9-U03: Complete Assistant Settings panel rendered inside Settings › Asisten AI.
pub fn render_assistant_settings(
    ui: &mut egui::Ui,
    state: &mut AssistantUiState,
    assistant_flag: bool,
    mcp_flag: bool,
) -> AssistantSettingsAction {
    let mut action = AssistantSettingsAction::None;

    ui.label(rich_bold("Asisten WahaDesk (lokal eksperimental)", 20.0, TEXT_BRIGHT));
    ui.add_space(4.0);
    ui.label(rich_regular(
        "Konfigurasi provider OpenAI/Anthropic dapat disimpan, tetapi provider belum tersambung untuk chat: jawaban saat ini hanya ringkasan lokal pesan belum dibaca. Default nonaktif.",
        12.5,
        TEXT_SECONDARY,
    ));
    ui.add_space(10.0);

    let mut enabled = assistant_flag;
    if ui
        .checkbox(&mut enabled, "Aktifkan asisten lokal eksperimental")
        .changed()
    {
        action = AssistantSettingsAction::ToggleAssistantEnabled(enabled);
    }

    ui.add_space(10.0);
    ui.horizontal(|ui| {
        for (st, lbl) in [
            (AssistantSettingsSubtab::Provider, "Penyedia (L18)"),
            (AssistantSettingsSubtab::Tools, "Alat & Izin (L19)"),
            (
                AssistantSettingsSubtab::PrivacyAndAudit,
                "Privasi, Cakupan & Audit (L20)",
            ),
        ] {
            let sel = state.subtab == st;
            if ui
                .add(
                    egui::Button::new(rich_medium(
                        lbl,
                        12.5,
                        if sel {
                            ACTIVE_PILL_TEXT
                        } else {
                            TEXT_SECONDARY
                        },
                    ))
                    .fill(if sel { ACTIVE_PILL_BG } else { BG_ELEVATED })
                    .corner_radius(egui::CornerRadius::same(16)),
                )
                .clicked()
            {
                state.subtab = st;
            }
        }
    });
    ui.add_space(14.0);

    match state.subtab {
        AssistantSettingsSubtab::Provider => {
            ui.label(rich_semibold("Format Penyedia", 13.5, TEXT_BRIGHT));
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut state.provider_cfg.kind,
                    ProviderKind::OpenAi,
                    "OpenAI-compatible (/chat/completions)",
                );
                ui.selectable_value(
                    &mut state.provider_cfg.kind,
                    ProviderKind::Anthropic,
                    "Anthropic-compatible (/v1/messages)",
                );
            });
            ui.add_space(8.0);
            ui.label(rich_medium("Base URL", 12.5, TEXT_PRIMARY));
            ui.add(
                egui::TextEdit::singleline(&mut state.provider_cfg.base_url)
                    .hint_text("https://api.openai.com/v1 atau http://127.0.0.1:11434/v1")
                    .desired_width(480.0),
            );
            match state.provider_cfg.resolved_endpoint_url() {
                Ok(url) => {
                    ui.label(rich_regular(
                        format!("URL akhir: {url}"),
                        11.5,
                        ACCENT_GREEN,
                    ));
                }
                Err(e) => {
                    ui.label(rich_regular(e.to_string(), 11.5, ACCENT_DANGER));
                }
            }
            ui.add_space(8.0);
            ui.label(rich_medium(
                "Nama Model (dinamis, tidak di-hardcode)",
                12.5,
                TEXT_PRIMARY,
            ));
            ui.add(
                egui::TextEdit::singleline(&mut state.provider_cfg.model)
                    .hint_text("Contoh: gpt-4o-mini, claude-sonnet-4-6, qwen2.5:7b")
                    .desired_width(480.0),
            );
            ui.add_space(8.0);
            ui.label(rich_medium(
                "API Key (disimpan di Windows Credential Manager, tidak pernah di SQLite)",
                12.5,
                TEXT_PRIMARY,
            ));
            ui.add(
                egui::TextEdit::singleline(&mut state.provider_api_key_draft)
                    .password(true)
                    .hint_text("Masukkan API key penyedia (opsional untuk Ollama lokal)")
                    .desired_width(480.0),
            );
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(BG_DOC_CARD)
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_max_width(520.0);
                    ui.label(rich_regular(
                        state.provider_cfg.consent_notice(),
                        11.5,
                        TEXT_SECONDARY,
                    ));
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut state.provider_consent_accepted,
                        "Saya memahami data apa yang dikirim ke URL di atas",
                    );
                });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        state.provider_consent_accepted,
                        egui::Button::new("Simpan Penyedia"),
                    )
                    .clicked()
                {
                    action = AssistantSettingsAction::SaveProviderConfig;
                }
                if ui.button("Tes Koneksi (Auth + Stream + Tool)").clicked() {
                    action = AssistantSettingsAction::TestProviderConnection;
                }
            });
            if let Some(ref st) = state.provider_test_status {
                ui.add_space(6.0);
                ui.label(rich_regular(st, 12.0, ACCENT_BLUE));
            }
        }
        AssistantSettingsSubtab::Tools => {
            ui.label(rich_regular(
                "Alat yang berstatus 'Mati' tidak dikirim ke model sama sekali (F9-S09). Setelah sesi membaca isi chat, semua alat tulis tetap memerlukan konfirmasi manusia walau diatur ke Otomatis (F9-S02).",
                12.0,
                TEXT_SECONDARY,
            ));
            ui.add_space(8.0);
            for spec in all_tool_specs() {
                let curr = state.policy.mode_of(spec.name);
                let is_write = spec.category == ToolCategory::Write;
                egui::Frame::new()
                    .fill(if is_write {
                        egui::Color32::from_rgb(0x22, 0x1B, 0x1D)
                    } else {
                        BG_MEDIA_CARD
                    })
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width().min(720.0));
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(rich_semibold(
                                    format!("{} · {}", spec.id, spec.name),
                                    13.0,
                                    if is_write { ACCENT_DANGER } else { TEXT_BRIGHT },
                                ));
                                ui.label(rich_regular(spec.description, 11.5, TEXT_SECONDARY));
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    for (m, lbl) in [
                                        (ToolMode::Auto, "Otomatis"),
                                        (ToolMode::Ask, "Tanya"),
                                        (ToolMode::Off, "Mati"),
                                    ] {
                                        if ui.selectable_label(curr == m, lbl).clicked() {
                                            action = AssistantSettingsAction::SetToolMode {
                                                tool_name: spec.name.to_string(),
                                                mode: m,
                                            };
                                        }
                                    }
                                },
                            );
                        });
                    });
                ui.add_space(4.0);
            }
        }
        AssistantSettingsSubtab::PrivacyAndAudit => {
            ui.label(rich_semibold("Cakupan Pembacaan Chat", 13.5, TEXT_BRIGHT));
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut state.policy.scope.kind,
                    ScopeKind::ActiveChat,
                    "Chat yang dibuka",
                );
                ui.selectable_value(
                    &mut state.policy.scope.kind,
                    ScopeKind::SelectedChats,
                    "Chat terpilih",
                );
                ui.selectable_value(
                    &mut state.policy.scope.kind,
                    ScopeKind::AllChats,
                    "Semua chat (kecuali terkunci/privasi)",
                );
            });
            ui.add_space(8.0);
            ui.checkbox(
                &mut state.policy.redaction_enabled,
                "Sensor otomatis OTP, nomor kartu, dan token sebelum dikirim ke AI (F9-S07)",
            );
            ui.label(rich_regular(
                format!(
                    "Batas kirim aktif: maksimum {} pesan/menit dan {} pesan/hari (tanpa broadcast).",
                    state.policy.max_sends_per_minute, state.policy.max_sends_per_day
                ),
                12.0,
                TEXT_SECONDARY,
            ));

            ui.add_space(12.0);
            ui.label(rich_semibold(
                "Konfigurasi MCP Lokal (server belum berjalan)",
                13.5,
                TEXT_BRIGHT,
            ));
            let mut mcp_on = mcp_flag;
            if ui
                .checkbox(
                    &mut mcp_on,
                    "Buat konfigurasi MCP lokal (server belum dijalankan)",
                )
                .changed()
            {
                action = AssistantSettingsAction::ToggleMcpServer(mcp_on);
            }
            if let Some(ref addr) = state.mcp_running_addr {
                ui.label(rich_regular(
                    format!("Konfigurasi MCP dibuat untuk http://{addr}/mcp, tetapi server belum berjalan"),
                    12.0,
                    ACCENT_GREEN,
                ));
            }

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label(rich_semibold(
                    format!("Log Audit Lokal ({} entri)", state.audit_log.len()),
                    13.5,
                    TEXT_BRIGHT,
                ));
                if ui.small_button("Ekspor Audit").clicked() {
                    action = AssistantSettingsAction::ExportAuditLog;
                }
                if ui.small_button("Hapus Audit").clicked() {
                    action = AssistantSettingsAction::ClearAuditLog;
                }
            });
            for rec in state.audit_log.iter().take(15) {
                ui.label(rich_regular(
                    format!(
                        "[{}] {} ({}) -> {} | {}",
                        rec.provider_name,
                        rec.tool_name,
                        rec.decision,
                        rec.outcome,
                        rec.args_summary
                    ),
                    11.5,
                    TEXT_SECONDARY,
                ));
            }

            ui.add_space(14.0);
            if ui
                .add(
                    egui::Button::new(rich_semibold(
                        "Matikan Asisten & Hapus Riwayatnya",
                        12.5,
                        egui::Color32::WHITE,
                    ))
                    .fill(ACCENT_DANGER),
                )
                .clicked()
            {
                action = AssistantSettingsAction::DisableAndClearHistory;
            }
        }
    }

    action
}
