use eframe::egui;

use crate::theme::*;
use crate::ui::anim::{
    anim_bool, anim_bool_asym, anim_hover, fade, DUR_COMPOSER_ACTION, DUR_HOVER, DUR_TRAY,
    DUR_TRAY_EXIT,
};
use crate::ui::emoji::render_emoji_picker;
use crate::ui::helpers::truncate_preview;
use crate::ui::icons::{icon_button, paint_icon, Icon};
use crate::ui::message_bubble::measure_wrapped_text;

pub enum ComposerAction {
    None,
    SendText,
    AttachMedia,
    AttachDocument,
    AttachAudio,
    AttachGif,
    AttachPoll,
    AttachLocation,
    AttachContact,
    ToggleStickerDrawer,
    ToggleEmojiPicker,
    InsertEmoji(String),
    StartVoiceRecord,
    StopAndSendVoice,
    CancelVoiceRecord,
    ClearReply,
    OpenWritingHelp,
}

/// Total height reserved for the emoji picker tray (frame + picker),
/// shared with `conversation.rs` canvas reservation.
pub const EMOJI_PICKER_H: f32 = 404.0;

/// Animation ids shared with `conversation.rs` (which reserves canvas space
/// for the drawers, so it must read the same animation progress).
pub fn emoji_drawer_anim_id() -> egui::Id {
    egui::Id::new("composer_emoji_drawer")
}
pub fn attach_drawer_anim_id() -> egui::Id {
    egui::Id::new("composer_attach_drawer")
}
pub fn sticker_drawer_anim_id() -> egui::Id {
    egui::Id::new("composer_sticker_drawer")
}

/// One WhatsApp-style attach-menu row (icon + label, full-width hover).
fn attach_row(ui: &mut egui::Ui, icon: Icon, label: &str, alpha: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(228.0, 40.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, 8.0, fade(BG_HOVER_SUBTLE, alpha));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    paint_icon(
        ui,
        icon,
        egui::Rect::from_center_size(
            egui::pos2(rect.left() + 22.0, rect.center().y),
            egui::vec2(19.0, 19.0),
        ),
        fade(ICON_MUTED, alpha),
    );
    ui.painter().text(
        egui::pos2(rect.left() + 44.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font_regular(14.5),
        fade(TEXT_PRIMARY, alpha),
    );
    resp.clicked()
}

/// F4-16 & F4-17: Floating pill composer (52px pill r=26 #242626, footer
/// margin 14, shadow blur 8 @0.20) with WhatsApp motion: emoji/attach
/// drawers slide up + fade (DUR_TRAY), mic <-> send crossfades/scales
/// (DUR_COMPOSER_ACTION), focus ring fades in/out (90/150 ms).
#[allow(clippy::too_many_arguments)]
pub fn render_composer_bar(
    ui: &mut egui::Ui,
    composer_text: &mut String,
    reply_target: Option<&crate::worker::ReplyTarget>,
    focus_request: &mut bool,
    sending_in_flight: bool,
    ambiguous_send_warning: bool,
    is_read_only: bool,
    is_recording: bool,
    recording_elapsed_s: u32,
    show_attach_menu: &mut bool,
    show_emoji_picker: &mut bool,
    show_sticker_drawer: bool,
    show_writing_help_btn: bool,
    focus_pending: &mut bool,
) -> ComposerAction {
    let mut action = ComposerAction::None;
    let ctx = ui.ctx().clone();
    // Fokus sekali setelah buka chat; baca-saja tidak pernah difokuskan.
    let want_focus = std::mem::take(focus_pending) && !is_read_only;
    // Baca-saja: tray lampiran/emoji tidak boleh tampil sama sekali
    // (sebelumnya tray dirender sebelum cek read-only di bawah).
    if is_read_only {
        *show_attach_menu = false;
        *show_emoji_picker = false;
    }

    // Esc closes any open drawer (C5-5).
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        *show_emoji_picker = false;
        *show_attach_menu = false;
    }

    let emoji_t = anim_bool_asym(
        &ctx,
        emoji_drawer_anim_id(),
        *show_emoji_picker,
        DUR_TRAY,
        DUR_TRAY_EXIT,
    );
    let attach_t = anim_bool_asym(
        &ctx,
        attach_drawer_anim_id(),
        *show_attach_menu,
        DUR_TRAY,
        DUR_TRAY_EXIT,
    );

    // Full emoji picker tray above composer (slide-up + fade): search,
    // category tabs, skin tone and recent (issue 6). Sprites are bundled
    // Twemoji, not OS-font glyphs.
    if emoji_t > 0.01 {
        ui.add_space((1.0 - emoji_t) * 10.0);
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(14, 0))
            .show(ui, |ui| {
                ui.set_opacity(emoji_t);
                egui::Frame::new()
                    .fill(BG_POPOVER)
                    .corner_radius(egui::CornerRadius::same(12))
                    .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(rich_semibold("Emoji", 13.0, TEXT_PRIMARY));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("Stiker").clicked() {
                                        *show_emoji_picker = false;
                                        action = ComposerAction::ToggleStickerDrawer;
                                    }
                                },
                            );
                        });
                        ui.add_space(4.0);
                        if let Some(seq) = render_emoji_picker(ui, EMOJI_PICKER_H - 52.0) {
                            action = ComposerAction::InsertEmoji(seq);
                        }
                    });
            });
        ui.add_space(4.0 * emoji_t);
    }

    // Attachment popover (+) as a WhatsApp-style vertical menu
    if attach_t > 0.01 {
        ui.add_space((1.0 - attach_t) * 10.0);
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(14, 0))
            .show(ui, |ui| {
                ui.set_opacity(attach_t);
                egui::Frame::new()
                    .fill(BG_POPOVER)
                    .corner_radius(egui::CornerRadius::same(12))
                    .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(6, 6))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            if attach_row(ui, Icon::Media, "Foto / Video", attach_t) {
                                *show_attach_menu = false;
                                action = ComposerAction::AttachMedia;
                            }
                            if attach_row(ui, Icon::Document, "Dokumen", attach_t) {
                                *show_attach_menu = false;
                                action = ComposerAction::AttachDocument;
                            }
                            if attach_row(ui, Icon::Volume, "Audio", attach_t) {
                                *show_attach_menu = false;
                                action = ComposerAction::AttachAudio;
                            }
                            if attach_row(ui, Icon::Emoji, "Stiker", attach_t) {
                                *show_attach_menu = false;
                                action = ComposerAction::ToggleStickerDrawer;
                            }
                            if attach_row(ui, Icon::Media, "GIF (MP4)", attach_t) {
                                *show_attach_menu = false;
                                action = ComposerAction::AttachGif;
                            }
                            if attach_row(ui, Icon::Document, "Polling", attach_t) {
                                *show_attach_menu = false;
                                action = ComposerAction::AttachPoll;
                            }
                            if attach_row(ui, Icon::Media, "Lokasi", attach_t) {
                                *show_attach_menu = false;
                                action = ComposerAction::AttachLocation;
                            }
                            if attach_row(ui, Icon::Document, "Kontak", attach_t) {
                                *show_attach_menu = false;
                                action = ComposerAction::AttachContact;
                            }
                        });
                    });
            });
        ui.add_space(4.0 * attach_t);
    }

    // Outer composer footer area (margin 14 kiri/kanan, bawah 12,
    // atas 4; total reservasi 68 = pill 52 + 4 + 12)
    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin {
            left: 14,
            right: 14,
            top: 4,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            if let Some(reply) = reply_target {
                let reply_t = anim_bool(
                    &ctx,
                    egui::Id::new("composer_reply_banner"),
                    true,
                    DUR_TRAY,
                );
                ui.add_space((1.0 - reply_t) * 6.0);
                egui::Frame::new()
                    .fill(BG_ELEVATED)
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.set_opacity(reply_t);
                        ui.horizontal(|ui| {
                            ui.label(rich_medium(
                                format!(
                                    "Membalas {}: {}",
                                    reply.display_name,
                                    truncate_preview(&reply.quoted_body, 60)
                                ),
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
            } else {
                // Keep the animation state primed so the next reply banner
                // animates in instead of appearing instantly.
                let _ = anim_bool(
                    &ctx,
                    egui::Id::new("composer_reply_banner"),
                    false,
                    DUR_TRAY,
                );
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

            // Floating 52px Pill (#242626, r=26, shadow blur 8 @0.20)
            let mut input_focused = false;
            let pill = egui::Frame::new()
                .fill(BG_INPUT)
                .corner_radius(egui::CornerRadius::same(COMPOSER_PILL_RADIUS as u8))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 2],
                    blur: 8,
                    spread: 0,
                    color: egui::Color32::from_rgba_unmultiplied(0, 0, 0, 51),
                })
                .inner_margin(egui::Margin::symmetric(8, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(COMPOSER_PILL_H - 16.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        if is_recording {
                            // Pulsing record dot + elapsed (WhatsApp voice note bar)
                            let now = ctx.input(|i| i.time);
                            // Repaint berkala saja: denyut 100 ms, atau
                            // 500 ms statis saat reduced-motion (timer
                            // detik tetap berjalan). Bukan tiap frame.
                            let rec_reduced = crate::ui::anim::reduced_motion();
                            ctx.request_repaint_after(std::time::Duration::from_millis(
                                if rec_reduced { 500 } else { 100 },
                            ));
                            let pulse = if rec_reduced {
                                1.0
                            } else {
                                0.55 + 0.45 * ((now * 4.0).sin() as f32 * 0.5 + 0.5)
                            };
                            let (dot_r, _) =
                                ui.allocate_exact_size(egui::vec2(22.0, 36.0), egui::Sense::hover());
                            ui.painter().circle_filled(
                                dot_r.center(),
                                6.0,
                                fade(ACCENT_DANGER, pulse),
                            );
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
                                    if ui
                                        .button("Batal")
                                        .on_hover_text("Batalkan rekaman")
                                        .clicked()
                                    {
                                        action = ComposerAction::CancelVoiceRecord;
                                    }
                                },
                            );
                            return;
                        }

                        // + Attach button (18px icon)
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

                        // Emoji / Sticker button (18px icon)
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

                        // D6: Writing help button ONLY when assistant feature is enabled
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

                        // Multiline input: Enter sends, Shift+Enter newline.
                        // Grows with measured wrapped rows up to ~5, then
                        // the TextEdit scrolls internally.
                        let enter_without_shift = ui.input(|i| {
                            i.key_pressed(egui::Key::Enter) && !i.modifiers.shift
                        });
                        let right_reserve = 48.0;
                        let input_w = (ui.available_width() - right_reserve).max(120.0);
                        let rows = if composer_text.is_empty() {
                            1
                        } else {
                            composer_text
                                .split('\n')
                                .map(|line| {
                                    measure_wrapped_text(
                                        &ctx,
                                        if line.is_empty() { " " } else { line },
                                        font_regular(15.0),
                                        input_w - 8.0,
                                    )
                                    .rows
                                    .max(1)
                                })
                                .sum::<usize>()
                                .clamp(1, 5)
                        };
                        let edit = ui.add_enabled(
                            !sending_in_flight,
                            egui::TextEdit::multiline(composer_text)
                                .frame(false)
                                .desired_rows(rows)
                                .desired_width(input_w)
                                .hint_text(rich_regular("Ketik pesan", 15.0, TEXT_SECONDARY))
                                .font(font_regular(15.0)),
                        );
                        if *focus_request {
                            edit.request_focus();
                            *focus_request = false;
                        }
                        if want_focus && !sending_in_flight {
                            edit.request_focus();
                        }
                        input_focused = edit.has_focus() || want_focus;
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

                        // Right action: mic <-> green send crossfade/scale
                        let has_text = !composer_text.trim().is_empty();
                        let send_t = anim_bool(
                            &ctx,
                            egui::Id::new("composer_send_action"),
                            has_text,
                            DUR_COMPOSER_ACTION,
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (act_r, act_resp) =
                                ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::click());
                            // Mic (fades/scales out as text appears)
                            if send_t < 0.99 {
                                if act_resp.hovered() && !has_text {
                                    ui.painter().circle_filled(
                                        act_r.center(),
                                        18.0,
                                        fade(BG_HOVER_SUBTLE, 1.0 - send_t),
                                    );
                                }
                                let mic_sz = 18.0 * (0.8 + 0.2 * (1.0 - send_t));
                                paint_icon(
                                    ui,
                                    Icon::Mic,
                                    egui::Rect::from_center_size(
                                        act_r.center(),
                                        egui::vec2(mic_sz, mic_sz),
                                    ),
                                    fade(ICON_MUTED, 1.0 - send_t),
                                );
                            }
                            // Send (green circle scales/fades in)
                            if send_t > 0.01 {
                                let radius = 18.0 * (0.55 + 0.45 * send_t);
                                ui.painter().circle_filled(
                                    act_r.center(),
                                    radius,
                                    fade(ACCENT_GREEN, send_t),
                                );
                                let icon_sz = 16.0 * (0.7 + 0.3 * send_t);
                                paint_icon(
                                    ui,
                                    Icon::Send,
                                    egui::Rect::from_center_size(
                                        act_r.center(),
                                        egui::vec2(icon_sz, icon_sz),
                                    ),
                                    fade(egui::Color32::from_rgb(0x0A, 0x0A, 0x0A), send_t),
                                );
                            }
                            let tip = if has_text {
                                "Kirim pesan (Enter)"
                            } else {
                                "Rekam pesan suara (Voice Note)"
                            };
                            if act_resp.on_hover_text(tip).clicked() {
                                if has_text {
                                    if !sending_in_flight {
                                        action = ComposerAction::SendText;
                                    }
                                } else {
                                    action = ComposerAction::StartVoiceRecord;
                                }
                            }
                        });
                    });
                });

            // Soft focus ring around the pill (fade masuk 90/keluar 150 ms)
            let focus_t = anim_hover(
                &ctx,
                egui::Id::new("composer_focus_ring"),
                input_focused,
            );
            if focus_t > 0.01 {
                ui.painter().rect_stroke(
                    pill.response.rect,
                    egui::CornerRadius::same(COMPOSER_PILL_RADIUS as u8),
                    egui::Stroke::new(1.0_f32, fade(ACCENT_GREEN, 0.45 * focus_t)),
                    egui::StrokeKind::Inside,
                );
            }
        });

    action
}
