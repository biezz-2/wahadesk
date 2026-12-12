use eframe::egui;

use crate::theme::*;
use crate::ui::helpers::truncate_preview;
use crate::ui::icons::{icon_button, paint_icon, Icon};

pub enum ComposerAction {
    None,
    SendText,
    AttachMedia,
    AttachDocument,
    AttachAudio,
    ToggleStickerDrawer,
    ToggleEmojiPicker,
    InsertEmoji(String),
    StartVoiceRecord,
    StopAndSendVoice,
    CancelVoiceRecord,
    ClearReply,
    OpenWritingHelp,
}

pub const QUICK_EMOJIS: &[&str] = &[
    "😀", "😂", "😊", "😍", "🙏", "👍", "🔥", "🎉", "❤️", "✅", "🤝", "📌", "💡", "😅", "🙌", "🚀",
];

/// F4-16 & F4-17: Floating pill composer (`68px` footer, `52px` pill `r=26 #242626`, shadow blur 8 @0.20).
#[allow(clippy::too_many_arguments)]
pub fn render_composer_bar(
    ui: &mut egui::Ui,
    composer_text: &mut String,
    reply_target: Option<&(String, String, String)>,
    sending_in_flight: bool,
    ambiguous_send_warning: bool,
    is_read_only: bool,
    is_recording: bool,
    recording_elapsed_s: u32,
    show_attach_menu: &mut bool,
    show_emoji_picker: &mut bool,
    show_sticker_drawer: bool,
    show_writing_help_btn: bool,
) -> ComposerAction {
    let mut action = ComposerAction::None;

    // Quick Emoji Picker Tray above composer
    if *show_emoji_picker {
        egui::Frame::new()
            .fill(BG_POPOVER)
            .corner_radius(egui::CornerRadius::same(12))
            .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
            .inner_margin(egui::Margin::symmetric(14, 8))
            .show(ui, |ui| {
                ui.set_width((ui.available_width() - 32.0).max(200.0));
                ui.horizontal_wrapped(|ui| {
                    for &em in QUICK_EMOJIS {
                        if ui
                            .add(egui::Button::new(egui::RichText::new(em).size(18.0)).frame(false))
                            .clicked()
                        {
                            action = ComposerAction::InsertEmoji(em.to_string());
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Stiker").clicked() {
                            *show_emoji_picker = false;
                            action = ComposerAction::ToggleStickerDrawer;
                        }
                    });
                });
            });
        ui.add_space(4.0);
    }

    // Attachment Popover Menu (+)
    if *show_attach_menu {
        egui::Frame::new()
            .fill(BG_POPOVER)
            .corner_radius(egui::CornerRadius::same(12))
            .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Foto / Video").clicked() {
                        *show_attach_menu = false;
                        action = ComposerAction::AttachMedia;
                    }
                    if ui.button("Dokumen").clicked() {
                        *show_attach_menu = false;
                        action = ComposerAction::AttachDocument;
                    }
                    if ui.button("Audio").clicked() {
                        *show_attach_menu = false;
                        action = ComposerAction::AttachAudio;
                    }
                    if ui.button("Stiker").clicked() {
                        *show_attach_menu = false;
                        action = ComposerAction::ToggleStickerDrawer;
                    }
                    if ui.small_button("Tutup").clicked() {
                        *show_attach_menu = false;
                    }
                });
            });
        ui.add_space(4.0);
    }

    // Outer 68px composer footer area
    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::symmetric(16, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            if let Some((_, rsender, rbody)) = reply_target {
                egui::Frame::new()
                    .fill(BG_ELEVATED)
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(rich_medium(
                                format!("Membalas {rsender}: {}", truncate_preview(rbody, 60)),
                                12.5,
                                ACCENT_GREEN,
                            ));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if icon_button(
                                        ui,
                                        Icon::Close,
                                        12.0,
                                        egui::vec2(24.0, 24.0),
                                        TEXT_SECONDARY,
                                        BG_HOVER_SUBTLE,
                                        "Batal balas",
                                    )
                                    .clicked()
                                    {
                                        action = ComposerAction::ClearReply;
                                    }
                                },
                            );
                        });
                    });
                ui.add_space(6.0);
            }

            if ambiguous_send_warning {
                ui.label(rich_regular(
                    "Status kirim tidak pasti (timeout). Periksa dulu sebelum kirim ulang (FR-008).",
                    12.0,
                    egui::Color32::from_rgb(245, 195, 75),
                ));
                ui.add_space(4.0);
            }

            if is_read_only {
                ui.label(rich_regular(
                    "Mode baca-saja: API key tidak memiliki izin 'send' (FR-022).",
                    12.5,
                    egui::Color32::from_rgb(220, 175, 80),
                ));
                return;
            }

            // Floating 52px Pill (#242626, r=26, shadow blur 8 @0.20, pad 0/16, gap 14)
            egui::Frame::new()
                .fill(BG_INPUT)
                .corner_radius(egui::CornerRadius::same(COMPOSER_PILL_RADIUS as u8))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 2],
                    blur: 8,
                    spread: 0,
                    color: egui::Color32::from_rgba_unmultiplied(0, 0, 0, 51),
                })
                .inner_margin(egui::Margin::symmetric(16, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(COMPOSER_PILL_H - 16.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;

                        if is_recording {
                            let mins = recording_elapsed_s / 60;
                            let secs = recording_elapsed_s % 60;
                            ui.label(rich_semibold(
                                format!("Merekam Voice Note {mins:02}:{secs:02}"),
                                13.5,
                                ACCENT_DANGER,
                            ));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let (send_r, send_resp) = ui.allocate_exact_size(
                                        egui::vec2(36.0, 36.0),
                                        egui::Sense::click(),
                                    );
                                    ui.painter().circle_filled(send_r.center(), 18.0, ACCENT_GREEN);
                                    paint_icon(
                                        ui,
                                        Icon::Send,
                                        egui::Rect::from_center_size(
                                            send_r.center(),
                                            egui::vec2(16.0, 16.0),
                                        ),
                                        egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                                    );
                                    if send_resp.on_hover_text("Kirim Voice Note").clicked() {
                                        action = ComposerAction::StopAndSendVoice;
                                    }
                                    ui.add_space(6.0);
                                    if ui.button("Batal").clicked() {
                                        action = ComposerAction::CancelVoiceRecord;
                                    }
                                },
                            );
                            return;
                        }

                        // + Attach button
                        if icon_button(
                            ui,
                            Icon::Attach,
                            18.0,
                            egui::vec2(32.0, 32.0),
                            if *show_attach_menu {
                                ACCENT_GREEN
                            } else {
                                ICON_MUTED
                            },
                            BG_HOVER_SUBTLE,
                            "Lampirkan Foto/Video, Dokumen, Audio, Stiker",
                        )
                        .clicked()
                        {
                            *show_attach_menu = !*show_attach_menu;
                            *show_emoji_picker = false;
                        }

                        // Emoji / Sticker button
                        if icon_button(
                            ui,
                            Icon::Emoji,
                            18.0,
                            egui::vec2(32.0, 32.0),
                            if *show_emoji_picker || show_sticker_drawer {
                                ACCENT_GREEN
                            } else {
                                ICON_MUTED
                            },
                            BG_HOVER_SUBTLE,
                            "Emoji & Stiker",
                        )
                        .clicked()
                        {
                            *show_emoji_picker = !*show_emoji_picker;
                            *show_attach_menu = false;
                            action = ComposerAction::ToggleEmojiPicker;
                        }

                        // D6: Writing help ✨ button ONLY when assistant feature is enabled
                        if show_writing_help_btn
                            && icon_button(
                                ui,
                                Icon::Sparkle,
                                17.0,
                                egui::vec2(32.0, 32.0),
                                ACCENT_BLUE,
                                BG_HOVER_SUBTLE,
                                "Bantuan menulis (Asisten WahaDesk)",
                            )
                            .clicked()
                        {
                            action = ComposerAction::OpenWritingHelp;
                        }

                        // Multiline text input: Enter sends, Shift+Enter inserts newline (F4-16)
                        let enter_without_shift = ui.input(|i| {
                            i.key_pressed(egui::Key::Enter) && !i.modifiers.shift
                        });
                        let right_reserve = 50.0;
                        let input_w = (ui.available_width() - right_reserve).max(120.0);
                        let edit = ui.add_enabled(
                            !sending_in_flight,
                            egui::TextEdit::multiline(composer_text)
                                .frame(false)
                                .desired_rows(1)
                                .desired_width(input_w)
                                .hint_text("Ketik pesan")
                                .font(font_regular(14.0)),
                        );
                        if edit.has_focus() && enter_without_shift && !composer_text.trim().is_empty()
                        {
                            // Remove trailing newline inserted by Enter before sending
                            if composer_text.ends_with('\n') {
                                composer_text.pop();
                            }
                            if !composer_text.trim().is_empty() {
                                action = ComposerAction::SendText;
                            }
                        }

                        // Right action: Send circle (#21C063) when text non-empty, Mic icon when empty
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !composer_text.trim().is_empty() {
                                let (send_r, send_resp) = ui.allocate_exact_size(
                                    egui::vec2(36.0, 36.0),
                                    egui::Sense::click(),
                                );
                                ui.painter().circle_filled(send_r.center(), 18.0, ACCENT_GREEN);
                                paint_icon(
                                    ui,
                                    Icon::Send,
                                    egui::Rect::from_center_size(
                                        send_r.center(),
                                        egui::vec2(16.0, 16.0),
                                    ),
                                    egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                                );
                                if !sending_in_flight
                                    && send_resp.on_hover_text("Kirim pesan (Enter)").clicked()
                                {
                                    action = ComposerAction::SendText;
                                }
                            } else if icon_button(
                                ui,
                                Icon::Mic,
                                18.0,
                                egui::vec2(36.0, 36.0),
                                ICON_MUTED,
                                BG_HOVER_SUBTLE,
                                "Rekam pesan suara (Voice Note)",
                            )
                            .clicked()
                            {
                                action = ComposerAction::StartVoiceRecord;
                            }
                        });
                    });
                });
        });

    action
}
