use crate::theme::*;
use eframe::egui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WritingHelpMode {
    Polish,
    Polite,
    Concise,
    TranslateIdEn,
}

/// U6: Pure local fallback rewrite preview (when offline/demo) — NEVER auto-sends!
pub fn apply_local_writing_help(draft: &str, mode: WritingHelpMode) -> String {
    let trimmed = draft.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match mode {
        WritingHelpMode::Polish => {
            let mut s = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
            if let Some(first) = s.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            if !s.ends_with(['.', '!', '?']) {
                s.push('.');
            }
            s
        }
        WritingHelpMode::Polite => {
            format!("Halo, mohon izin menyampaikan: {trimmed}. Terima kasih banyak.")
        }
        WritingHelpMode::Concise => trimmed.chars().take(120).collect(),
        WritingHelpMode::TranslateIdEn => {
            format!("[Terjemahan belum tersedia; draf lokal] {trimmed}")
        }
    }
}

pub enum WritingHelpAction {
    None,
    RunMode(WritingHelpMode),
    InsertIntoComposer(String),
    Close,
}

/// U6: Composer Writing Help modal (`✨`) — inserts draft into composer ONLY, NEVER auto-sends!
pub fn render_writing_help_modal(
    ctx: &egui::Context,
    open: &mut bool,
    current_draft: &str,
    preview_result: &Option<String>,
) -> WritingHelpAction {
    if !*open {
        return WritingHelpAction::None;
    }
    let mut action = WritingHelpAction::None;
    egui::Window::new("Bantuan Menulis Lokal Eksperimental")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_max_width(440.0);
            ui.label(rich_regular(
                "Bantuan menulis lokal eksperimental (bukan AI): hasil hanya mengisi kolom ketik dan tidak pernah mengirim pesan otomatis. Terjemahan belum tersedia.",
                12.0,
                TEXT_SECONDARY,
            ));
            ui.add_space(8.0);
            if current_draft.trim().is_empty() {
                ui.label(rich_regular(
                    "Ketik draf singkat di kolom pesan terlebih dahulu.",
                    12.5,
                    ACCENT_DANGER,
                ));
            } else {
                ui.horizontal_wrapped(|ui| {
                    for (mode, lbl) in [
                        (WritingHelpMode::Polish, "Rapikan"),
                        (WritingHelpMode::Polite, "Lebih sopan"),
                        (WritingHelpMode::Concise, "Lebih singkat"),
                        (WritingHelpMode::TranslateIdEn, "Terjemahkan (belum tersedia)"),
                    ] {
                        let resp = ui.add_enabled(
                            mode != WritingHelpMode::TranslateIdEn,
                            egui::Button::new(lbl),
                        );
                        let resp = if mode == WritingHelpMode::TranslateIdEn {
                            resp.on_disabled_hover_text(
                                "Terjemahan belum tersedia di bantuan menulis lokal",
                            )
                        } else {
                            resp
                        };
                        if resp.clicked() {
                            action = WritingHelpAction::RunMode(mode);
                        }
                    }
                });
            }

            if let Some(ref res) = preview_result {
                ui.add_space(10.0);
                egui::Frame::new()
                    .fill(BG_DOC_CARD)
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(rich_regular(res, 13.0, TEXT_PRIMARY));
                    });
                ui.add_space(8.0);
                if ui.button("Masukkan ke Kolom Ketik").clicked() {
                    action = WritingHelpAction::InsertIntoComposer(res.clone());
                    *open = false;
                }
            }

            ui.add_space(10.0);
            if ui.button("Tutup").clicked() {
                *open = false;
                action = WritingHelpAction::Close;
            }
        });
    action
}
