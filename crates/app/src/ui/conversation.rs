use chrono::{Local, TimeZone};
use eframe::egui;
use wahadesk_core::MessageDirection;

use crate::app_state::WahaDeskApp;
use crate::theme::{
    font_regular, font_semibold, rgba_const, rich_medium, rich_regular, rich_semibold,
    ACCENT_DANGER, ACCENT_GREEN, BG_DATE_PILL_ALT, BG_ELEVATED, BG_HOVER_SUBTLE, BG_POPOVER,
    BG_QUOTE_IN, BG_SURFACE, BORDER_SUBTLE, ICON_MUTED, TEXT_BRIGHT, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::ui::anim::{
    anim_bool, anim_bool_asym, anim_hover, entrance, exit_alpha, fade, menu_pos, reduced_motion,
    DUR_DRAWER, DUR_MENU, DUR_MENU_EXIT, DUR_MESSAGE, DUR_POPOVER, DUR_TRAY, DUR_TRAY_EXIT,
};
use crate::ui::avatar::draw_circle_avatar;
use crate::ui::composer::{
    attach_drawer_anim_id, emoji_drawer_anim_id, render_composer_bar, sticker_drawer_anim_id,
    ComposerAction, EMOJI_PICKER_H,
};
use crate::ui::emoji::paint_emoji_centered;
use crate::ui::helpers::{
    format_short_time_with_today, sender_name_color, truncate_preview, BG_BUBBLE_IN, BG_BUBBLE_OUT,
    BG_CHAT_CANVAS, BG_HEADER, BG_SIDEBAR, TEXT_MUTED,
};
use crate::ui::icons::{icon_button, inline_icon, paint_icon, Icon};
use crate::ui::media_viewer::{format_media_duration, media_caption, MediaKind, MediaPreviewState};
use crate::ui::message_bubble::{
    bubble_content_width, bubble_corner_radius, compute_unread_banner_index, ellipsis_to_width,
    format_date_pill, is_dangerous_executable_ext, measure_text_width, measure_wrapped_text,
    meta_cluster_width, paint_meta_cluster, render_document_card, render_rich_message_text,
    should_group_messages, truncate_to_max_rows, MetaPlacement, BUBBLE_MAX_W, BUBBLE_PAD_X,
    META_ROW_H,
};
use crate::ui::message_ops::{
    msg_ops_dialog_open, open_msg_ops_dialog, render_msg_ops_dialog, MsgOpsDialog,
};
use crate::ui::{MediaHubTab, RightDrawerMode};
use crate::worker::{canonical_user_jid, AppCommand, ReplyTarget};

/// Original procedural doodle wallpaper on the chat canvas (C2-8).
/// Set to `false` to disable; a user-facing toggle needs a settings field
/// owned by the coordinator (app_state), so this constant is the switch
/// until then.
pub const SHOW_CHAT_WALLPAPER: bool = true;

/// Paint a faint, original tile pattern (circles, stars, squiggles, dots)
/// fixed to the canvas rect — it does not scroll with the messages.
/// Only tiles intersecting `rect` are drawn; no cache/texture needed.
fn paint_chat_wallpaper(ui: &egui::Ui, rect: egui::Rect, theme_idx: usize) {
    // Tema obrolan sungguhan: warna kanvas + tinta doodle per tema
    // (0 Dark FigCraft, 1 Midnight Slate, 2 Deep Forest).
    let (canvas, ink_rgb, accent_rgb) = match theme_idx {
        1 => (
            egui::Color32::from_rgb(0x11, 0x18, 0x24),
            (0x9D, 0xC3, 0xE6),
            (0x53, 0xA6, 0xFD),
        ),
        2 => (
            egui::Color32::from_rgb(0x0D, 0x1F, 0x18),
            (0xA7, 0xD7, 0xB8),
            (0x21, 0xC0, 0x63),
        ),
        _ => (BG_CHAT_CANVAS, (255, 255, 255), (0x21, 0xC0, 0x63)),
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, canvas);
    if !SHOW_CHAT_WALLPAPER {
        return;
    }
    let tile = 184.0_f32;
    let cols = (rect.width() / tile).ceil() as i32 + 1;
    let rows = (rect.height() / tile).ceil() as i32 + 1;
    // Very low alpha so text stays perfectly readable (WhatsApp-like).
    let ink = egui::Color32::from_rgba_unmultiplied(ink_rgb.0, ink_rgb.1, ink_rgb.2, 13);
    let ink_soft = egui::Color32::from_rgba_unmultiplied(ink_rgb.0, ink_rgb.1, ink_rgb.2, 10);
    let ink_green =
        egui::Color32::from_rgba_unmultiplied(accent_rgb.0, accent_rgb.1, accent_rgb.2, 11);
    for ty in 0..rows {
        for tx in 0..cols {
            // Deterministic per-tile pseudo-random stream (LCG).
            let mut seed = (tx as u32).wrapping_mul(0x9E37_79B1)
                ^ (ty as u32).wrapping_mul(0x85EB_CA6B)
                ^ 0x27D4_EB2F;
            let mut rnd = move || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((seed >> 16) & 0x7FFF) as f32 / 32767.0
            };
            let origin = egui::pos2(
                rect.left() + tx as f32 * tile,
                rect.top() + ty as f32 * tile,
            );
            for i in 0..6 {
                let cx = origin.x + 18.0 + rnd() * (tile - 36.0);
                let cy = origin.y + 18.0 + rnd() * (tile - 36.0);
                let r = 5.0 + rnd() * 9.0;
                let color = if i % 3 == 2 {
                    ink_green
                } else if i % 2 == 0 {
                    ink
                } else {
                    ink_soft
                };
                let stroke = egui::Stroke::new(1.2_f32, color);
                match (rnd() * 6.0) as u32 {
                    0 => {
                        painter.circle_stroke(egui::pos2(cx, cy), r, stroke);
                    }
                    1 => {
                        // Four-point star / sparkle.
                        painter
                            .line_segment([egui::pos2(cx, cy - r), egui::pos2(cx, cy + r)], stroke);
                        painter
                            .line_segment([egui::pos2(cx - r, cy), egui::pos2(cx + r, cy)], stroke);
                        painter.circle_filled(egui::pos2(cx, cy), 1.6, color);
                    }
                    2 => {
                        // Squiggle.
                        let pts: Vec<egui::Pos2> = (0..=8)
                            .map(|k| {
                                let t = k as f32 / 8.0;
                                egui::pos2(
                                    cx - r + t * 2.0 * r,
                                    cy + (t * std::f32::consts::TAU).sin() * r * 0.35,
                                )
                            })
                            .collect();
                        painter.add(egui::Shape::line(pts, stroke));
                    }
                    3 => {
                        painter.circle_filled(egui::pos2(cx, cy), 2.2, color);
                        painter.circle_stroke(egui::pos2(cx + r, cy + r * 0.6), r * 0.45, stroke);
                    }
                    4 => {
                        // Leaf-ish arc pair.
                        painter.circle_stroke(egui::pos2(cx, cy), r * 0.8, stroke);
                        painter.line_segment(
                            [
                                egui::pos2(cx - r * 0.55, cy + r * 0.55),
                                egui::pos2(cx + r * 0.55, cy - r * 0.55),
                            ],
                            stroke,
                        );
                    }
                    _ => {
                        // Triangle outline.
                        painter.add(egui::Shape::closed_line(
                            vec![
                                egui::pos2(cx, cy - r),
                                egui::pos2(cx + r, cy + r * 0.8),
                                egui::pos2(cx - r, cy + r * 0.8),
                            ],
                            stroke,
                        ));
                    }
                }
            }
        }
    }
}

/// One-shot fade-in progress for an element id (pills, banners): the first
/// frame it is rendered starts the entrance, later frames settle at 1.0.
fn entrance_once(ctx: &egui::Context, id: egui::Id, dur: f32) -> f32 {
    let now = ctx.input(|i| i.time);
    let first = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with::<f64>(id, || now));
    entrance(ctx, first, dur)
}

#[derive(Default, Clone)]
struct SeenMessages {
    chat_id: String,
    opened_at: f64,
    seen: std::collections::HashMap<String, f64>,
}

/// Entrance progress (0..1) per message. History/demo messages present when
/// a chat is opened (or bulk-loaded right after) never animate; only a
/// message that appears later near the end of the list fades/slides in
/// (DUR_MESSAGE), like WhatsApp.
fn message_entrance_progress(
    ctx: &egui::Context,
    chat_id: &str,
    message_ids: &[String],
    now: f64,
) -> Vec<f32> {
    let id = egui::Id::new("wahadesk_seen_messages");
    let first_seen: Vec<f64> = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_insert_with::<SeenMessages>(id, SeenMessages::default);
        if state.chat_id != chat_id {
            state.chat_id = chat_id.to_string();
            state.opened_at = now;
            state.seen = message_ids
                .iter()
                .map(|m| (m.clone(), now - DUR_MESSAGE as f64))
                .collect();
        } else {
            let unseen: Vec<usize> = message_ids
                .iter()
                .enumerate()
                .filter(|(_, m)| !state.seen.contains_key(m.as_str()))
                .map(|(i, _)| i)
                .collect();
            // Bulk load / async history right after opening: no animation.
            let bulk = now - state.opened_at < 0.4 || unseen.len() > 3;
            for i in unseen {
                let near_end = i + 3 >= message_ids.len();
                let t0 = if bulk || !near_end {
                    now - DUR_MESSAGE as f64
                } else {
                    now
                };
                state.seen.insert(message_ids[i].clone(), t0);
            }
            if state.seen.len() > message_ids.len() + 64 {
                let keep: std::collections::HashSet<&String> = message_ids.iter().collect();
                state.seen.retain(|k, _| keep.contains(k));
            }
        }
        message_ids
            .iter()
            .map(|m| state.seen.get(m).copied().unwrap_or(now))
            .collect()
    });
    first_seen
        .iter()
        .map(|t0| entrance(ctx, *t0, DUR_MESSAGE))
        .collect()
}

/// Cached wrapped-text measurement per message (keyed by message id +
/// wrap width + text hash), so scrolling a long conversation does not
/// re-layout every message on every frame.
fn cached_text_measure(
    ctx: &egui::Context,
    message_id: &str,
    text: &str,
    max_w: f32,
) -> crate::ui::message_bubble::WrappedMeasure {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    let hash = hasher.finish();
    let key = (message_id.to_string(), max_w.round() as i32);
    let cache_id = egui::Id::new("wahadesk_measure_cache");
    type Cache =
        std::collections::HashMap<(String, i32), (u64, crate::ui::message_bubble::WrappedMeasure)>;
    if let Some(hit) = ctx.data_mut(|d| {
        d.get_temp_mut_or_insert_with::<Cache>(cache_id, Cache::default)
            .get(&key)
            .copied()
    }) {
        if hit.0 == hash {
            return hit.1;
        }
    }
    let measured = measure_wrapped_text(ctx, text, font_regular(14.0), max_w);
    ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_insert_with::<Cache>(cache_id, Cache::default);
        if cache.len() > 10_000 {
            cache.clear();
        }
        cache.insert(key, (hash, measured));
    });
    measured
}

/// State menu konteks pesan custom (pengganti `context_menu` bawaan
/// egui yang tidak bisa dianimasikan). Disimpan di data sementara egui
/// agar tidak mengubah struct aplikasi; satu menu untuk seluruh panel.
#[derive(Clone)]
struct MessageMenuState {
    chat_id: String,
    msg_id: String,
    /// Rect chevron, atau rect titik di posisi klik kanan.
    anchor: egui::Rect,
    /// Chevron: tepi kanan menu sejajar anchor. Klik kanan: tepi kiri
    /// menu di titik klik.
    align_right: bool,
    opened_at: f64,
    closing_since: Option<f64>,
    menu_rect: Option<egui::Rect>,
}

fn message_menu_id() -> egui::Id {
    egui::Id::new("wahadesk_message_context_menu")
}

fn load_message_menu(ctx: &egui::Context) -> Option<MessageMenuState> {
    ctx.data_mut(|d| d.get_temp::<MessageMenuState>(message_menu_id()))
}

fn store_message_menu(ctx: &egui::Context, state: Option<MessageMenuState>) {
    ctx.data_mut(|d| match state {
        Some(st) => {
            d.insert_temp(message_menu_id(), st);
        }
        None => {
            d.remove::<MessageMenuState>(message_menu_id());
        }
    });
}

/// Mulai animasi keluar menu pesan bila sedang terbuka (dipakai Esc
/// global / ganti tab dari app_state agar menu tidak tertinggal).
pub(crate) fn message_menu_open(ctx: &egui::Context) -> bool {
    load_message_menu(ctx).is_some_and(|st| st.closing_since.is_none())
}

pub(crate) fn close_message_menu(ctx: &egui::Context) {
    if let Some(mut st) = load_message_menu(ctx) {
        if st.closing_since.is_none() {
            st.closing_since = Some(ctx.input(|i| i.time));
            store_message_menu(ctx, Some(st));
        }
    }
}

/// WhatsApp-style context-menu row (full width, left-aligned label).
/// Tinggi/baris tetap selama animasi menu agar target klik stabil;
/// hanya alpha + hover (masuk 90/keluar 150 ms) yang bergerak.
fn menu_row(ui: &mut egui::Ui, label: &str, alpha: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(224.0, 34.0), egui::Sense::click());
    let hover_t = anim_hover(
        ui.ctx(),
        resp.id.with("wahadesk_msg_menu_row_hover"),
        resp.hovered(),
    );
    if hover_t > 0.01 {
        ui.painter()
            .rect_filled(rect, 6.0, fade(BG_HOVER_SUBTLE, hover_t * alpha));
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ui.painter().text(
        egui::pos2(rect.left() + 12.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font_regular(14.0),
        fade(TEXT_PRIMARY, alpha),
    );
    resp.clicked()
}

impl WahaDeskApp {
    pub(crate) fn render_conversation_panel(
        &mut self,
        ctx: &egui::Context,
        today: chrono::NaiveDate,
    ) {
        let now_secs = ctx.input(|i| i.time);
        let window_focused = ctx.input(|i| i.focused);

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_CHAT_CANVAS).inner_margin(0.0))
            .show(ctx, |ui| {
                // Global local FTS search result strip (when Enter pressed in Col 2 search)
                if !self.search_results.is_empty() {
                    let mut jump_target: Option<(String, String)> = None;
                    egui::Frame::new()
                        .fill(BG_HEADER)
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(rich_semibold(
                                    match self.search_total {
                                        Some(total) => format!(
                                            "Hasil Pencarian Lokal ({} dari {} pesan di riwayat tersimpan lokal, termasuk halaman lama yang sudah dimuat)",
                                            self.search_results.len(),
                                            total
                                        ),
                                        None => format!(
                                            "Hasil Pencarian Lokal ({} pesan di riwayat tersimpan lokal)",
                                            self.search_results.len()
                                        ),
                                    },
                                    13.0,
                                    TEXT_BRIGHT,
                                ));
                                if ui.small_button("Bersihkan").clicked() {
                                    self.search_results.clear();
                                    self.search_total = None;
                                }
                            });
                            // Hasil dari chat terkunci yang belum dibuka
                            // PIN-nya tidak ditampilkan/dilompati.
                            let visible_results: Vec<_> = self
                                .search_results
                                .iter()
                                .filter(|m| {
                                    !self.chats.iter().any(|c| {
                                        c.chat_id == m.chat_id
                                            && c.is_locked
                                            && !self.unlocked_chats.contains(&c.chat_id)
                                    })
                                })
                                .take(6)
                                .collect();
                            for m in visible_results {
                                let row = ui
                                    .selectable_label(
                                        false,
                                        rich_regular(
                                            format!(
                                                "[{}] {}",
                                                m.sender_name
                                                    .as_deref()
                                                    .unwrap_or(m.chat_id.as_str()),
                                                truncate_preview(&m.body, 72)
                                            ),
                                            12.5,
                                            TEXT_SECONDARY,
                                        ),
                                    )
                                    .on_hover_text("Klik untuk melompat ke pesan");
                                if row.clicked() {
                                    jump_target = Some((m.chat_id.clone(), m.message_id.clone()));
                                }
                            }
                        });
                    if let Some((cid, mid)) = jump_target {
                        if self.selected_chat_id.as_deref() != Some(cid.as_str()) {
                            self.open_chat(cid, window_focused);
                        }
                        self.scroll_to_message_id = Some(mid.clone());
                        self.highlighted_message_id = Some((mid, now_secs));
                    }
                }

                let Some(chat_id) = self.selected_chat_id.clone() else {
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(rich_semibold("WahaDesk", 28.0, TEXT_PRIMARY));
                            ui.add_space(6.0);
                            ui.label(rich_regular(
                                "Pilih percakapan di panel kiri atau klik tombol + untuk memulai chat.",
                                13.5,
                                TEXT_SECONDARY,
                            ));
                        });
                    });
                    return;
                };

                let chat_snapshot = self.current_chat().cloned();
                let chat_title = chat_snapshot
                    .as_ref()
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| chat_id.clone());
                let is_group = chat_id.ends_with("@g.us");
                let is_channel = chat_id.ends_with("@newsletter");
                let is_locked_chat = chat_snapshot
                    .as_ref()
                    .map(|c| c.is_locked)
                    .unwrap_or(false);
                let locked_behind_pin = is_locked_chat && !self.unlocked_chats.contains(&chat_id);
                // Guard P0: pesan aktif yang bukan milik chat terpilih
                // tidak pernah dirender (kanvas kosong/skeleton saja).
                if self.messages_chat_id.as_deref() != Some(chat_id.as_str()) {
                    self.messages.clear();
                    self.messages_chat_id = Some(chat_id.clone());
                }

                // F4-15: Only mark active chat read when window actually has OS focus and chat is unlocked
                if Self::should_send_read_receipt(
                    window_focused,
                    chat_snapshot
                        .as_ref()
                        .map(|c| c.unread_count > 0)
                        .unwrap_or(false),
                    locked_behind_pin,
                ) {
                    if let Some(c) = self.chats.iter_mut().find(|c| c.chat_id == chat_id) {
                        c.unread_count = 0;
                    }
                    // Jendela kembali fokus saat chat terbuka: kirim
                    // read receipt nyata (sekali, karena unread kini 0).
                    if let Some(acc_id) = self.selected_account_id.clone() {
                        self.send_cmd(AppCommand::MarkChatRead {
                            account_id: acc_id,
                            chat_id: chat_id.clone(),
                        });
                    }
                }

                // Presence nyata (typing segar/online/terakhir dilihat)
                // menang atas subtitle faktual; tanpa data presence,
                // tidak ada klaim online/mengetik sama sekali.
                let presence_sub = if is_channel {
                    None
                } else {
                    self.presence_subtitle(&chat_id, is_group, Local::now().timestamp())
                };
                let presence_typing = presence_sub
                    .as_ref()
                    .map(|(_, typing)| *typing)
                    .unwrap_or(false);
                if presence_typing {
                    // Bangunkan UI agar indikator basi hilang tepat waktu.
                    ctx.request_repaint_after(std::time::Duration::from_secs(1));
                }
                let dynamic_subtitle = if let Some((text, _)) = presence_sub {
                    text
                } else if is_group {
                    // Subtitle grup WhatsApp = daftar peserta, bukan
                    // "{N} anggota". Sumber: metadata grup; cadangan:
                    // pengirim yang teramati di pesan termuat.
                    let mut names: Vec<String> = Vec::new();
                    if let Some(meta) = self.group_metadata.get(&chat_id) {
                        for m in &meta.members {
                            let n = if !m.name.trim().is_empty() {
                                m.name.trim().to_string()
                            } else if !m.phone.trim().is_empty() {
                                m.phone.trim().to_string()
                            } else {
                                continue;
                            };
                            if !names.contains(&n) {
                                names.push(n);
                            }
                        }
                    }
                    if names.is_empty() {
                        for m in &self.messages {
                            if let Some(n) = m
                                .sender_name
                                .as_deref()
                                .map(str::trim)
                                .filter(|n| !n.is_empty())
                            {
                                if !names.iter().any(|x| x == n) {
                                    names.push(n.to_string());
                                }
                            }
                        }
                    }
                    if !names.is_empty() {
                        names.join(", ")
                    } else {
                        let cnt = chat_snapshot
                            .as_ref()
                            .map(|c| c.participant_count)
                            .unwrap_or(0);
                        if cnt > 0 {
                            format!("{cnt} anggota")
                        } else {
                            "Grup".to_string()
                        }
                    }
                } else if is_channel {
                    "Saluran WhatsApp".to_string()
                } else {
                    // Only PN JIDs yield a phone; LID digits never show.
                    match wahadesk_core::format_phone_from_jid(&chat_id) {
                        Some(phone) => format!("{phone} · klik untuk info kontak"),
                        None => "Klik untuk info kontak".to_string(),
                    }
                };

                // F4-06: Header 64px: avatar 40, title 16px SemiBold, dynamic subtitle; right gap 16
                egui::Frame::new()
                    .fill(BG_SURFACE)
                    .inner_margin(egui::Margin::symmetric(16, 12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_min_height(40.0);
                        ui.horizontal(|ui| {
                            // Title/subtitle ellipsize by measured pixel
                            // width (avatar 40 + gap 12 + right actions).
                            let title_max_w =
                                (ui.available_width() - 40.0 - 12.0 - 196.0).max(110.0);
                            let title_disp = ellipsis_to_width(
                                ctx,
                                &chat_title,
                                font_semibold(16.0),
                                title_max_w,
                            );
                            let is_typing = presence_typing;
                            let subtitle_disp = ellipsis_to_width(
                                ctx,
                                &dynamic_subtitle,
                                font_regular(13.0),
                                title_max_w,
                            );
                            let header_left = ui
                                .horizontal(|ui| {
                                    draw_circle_avatar(
                                        ui,
                                        40.0,
                                        &chat_title,
                                        self.avatar_textures.get(&chat_id),
                                        None,
                                    );
                                    ui.add_space(12.0);
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.set_max_width(title_max_w);
                                        ui.add(
                                            egui::Label::new(rich_semibold(
                                                title_disp,
                                                16.0,
                                                TEXT_BRIGHT,
                                            ))
                                            .truncate(),
                                        )
                                        .on_hover_text(&chat_title);
                                        if is_typing {
                                            // Animated typing dots (green).
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 3.0;
                                                ui.label(rich_regular(
                                                    "mengetik",
                                                    12.0,
                                                    ACCENT_GREEN,
                                                ));
                                                let now = ctx.input(|i| i.time);
                                                // Reduced-motion: titik statis
                                                // tanpa repaint berkala (repaint
                                                // 1 dtk untuk kedaluwarsa
                                                // presence tetap di atas).
                                                let typing_reduced = reduced_motion();
                                                if !typing_reduced {
                                                    ctx.request_repaint_after(
                                                        std::time::Duration::from_millis(33),
                                                    );
                                                }
                                                for k in 0..3 {
                                                    let phase =
                                                        ((now * 2.4) - k as f64 * 0.35).sin() as f32;
                                                    let a = if typing_reduced {
                                                        0.85
                                                    } else {
                                                        0.35 + 0.65 * (phase * 0.5 + 0.5)
                                                    };
                                                    let (dr, _) = ui.allocate_exact_size(
                                                        egui::vec2(5.0, 12.0),
                                                        egui::Sense::hover(),
                                                    );
                                                    ui.painter().circle_filled(
                                                        egui::pos2(
                                                            dr.center().x,
                                                            dr.center().y + 2.0,
                                                        ),
                                                        2.0,
                                                        fade(ACCENT_GREEN, a),
                                                    );
                                                }
                                            });
                                        } else {
                                            ui.add(
                                                egui::Label::new(rich_regular(
                                                    subtitle_disp,
                                                    13.0,
                                                    TEXT_SECONDARY,
                                                ))
                                                .truncate(),
                                            )
                                            .on_hover_text(&dynamic_subtitle);
                                        }
                                    });
                                })
                                .response
                                .interact(egui::Sense::click());
                            crate::ui::responsive::a11y(
                                &header_left,
                                egui::WidgetType::Button,
                                if is_group {
                                    format!("Info grup {chat_title}")
                                } else {
                                    format!("Info kontak {chat_title}")
                                },
                                None,
                            );
                            crate::ui::responsive::focus_ring(ui, &header_left, 12.0, 0.0);
                            let header_left = header_left.on_hover_text(if is_group {
                                    "Info grup"
                                } else {
                                    "Info kontak"
                                });
                            if header_left.clicked() && !locked_behind_pin {
                                self.right_drawer =
                                    if self.right_drawer == RightDrawerMode::GroupInfo {
                                        RightDrawerMode::None
                                    } else {
                                        RightDrawerMode::GroupInfo
                                    };
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;

                                    // More menu (Screen 12)
                                    let more_btn = icon_button(
                                        ui,
                                        Icon::More,
                                        20.0,
                                        egui::vec2(40.0, 40.0),
                                        TEXT_BRIGHT,
                                        BG_HOVER_SUBTLE,
                                        "Menu opsi chat",
                                    );
                                    let more_anchor = more_btn.rect.right_bottom();
                                    if more_btn.clicked() {
                                        self.chat_options_target =
                                            Some(chat_id.clone());
                                        self.chat_options_anchor = more_anchor;
                                        self.chat_options_open = !self.chat_options_open;
                                        if self.chat_options_open {
                                            self.chat_options_opened_at = now_secs;
                                        }
                                    }

                                    // Search Messages (Screen 10 & 11)
                                    let search_active =
                                        self.right_drawer == RightDrawerMode::SearchMessages;
                                    if icon_button(
                                        ui,
                                        Icon::Search,
                                        20.0,
                                        egui::vec2(40.0, 40.0),
                                        if search_active {
                                            ACCENT_GREEN
                                        } else {
                                            TEXT_BRIGHT
                                        },
                                        BG_HOVER_SUBTLE,
                                        "Cari pesan & kalender (Ctrl+F)",
                                    )
                                    .clicked()
                                        && !locked_behind_pin
                                    {
                                        self.right_drawer = if search_active {
                                            RightDrawerMode::None
                                        } else {
                                            RightDrawerMode::SearchMessages
                                        };
                                        if !search_active {
                                            self.focus_drawer_search = true;
                                        }
                                    }

                                    // 1x20 vertical divider (F4-06)
                                    let (div_r, _) = ui.allocate_exact_size(
                                        egui::vec2(1.0, 20.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(div_r, 0.0, BORDER_SUBTLE);

                                    // Ikon video + suara SELALU tampil seperti WhatsApp.
                                    // Bila fitur/engine belum mendukung: redup,
                                    // tooltip jujur, klik = banner penjelasan.
                                    // (Layout RTL: render suara dulu agar visual
                                    // kiri->kanan = video, suara, divider, cari, menu.)
                                    let is_demo_calls = matches!(
                                        self.runtime,
                                        crate::app_state::AppRuntime::Demo(_)
                                    );
                                    let calls_ready = is_demo_calls
                                        || (self.feature_flags.calls_audio
                                            && self
                                                .engine_capabilities
                                                .supports_any_calls());
                                    let video_ready = calls_ready
                                        && (is_demo_calls || self.feature_flags.calls_video);
                                    if icon_button(
                                        ui,
                                        Icon::Phone,
                                        20.0,
                                        egui::vec2(40.0, 40.0),
                                        if calls_ready { TEXT_BRIGHT } else { ICON_MUTED },
                                        BG_HOVER_SUBTLE,
                                        if is_demo_calls {
                                            "Simulasi panggilan suara (demo)"
                                        } else if calls_ready {
                                            "Mulai panggilan suara"
                                        } else {
                                            "Panggilan suara belum tersedia"
                                        },
                                    )
                                    .clicked()
                                        && !locked_behind_pin
                                    {
                                        if calls_ready {
                                            self.start_outgoing_call(
                                                chat_id.clone(),
                                                chat_title.clone(),
                                                false,
                                                is_group,
                                            );
                                        } else {
                                            self.banner_info = Some(
                                                "Panggilan suara belum tersedia di WahaDesk (fitur/engine belum mendukung)."
                                                    .to_string(),
                                            );
                                        }
                                    }
                                    if icon_button(
                                        ui,
                                        Icon::VideoCall,
                                        22.0,
                                        egui::vec2(40.0, 40.0),
                                        if video_ready { TEXT_BRIGHT } else { ICON_MUTED },
                                        BG_HOVER_SUBTLE,
                                        if video_ready {
                                            "Mulai panggilan video"
                                        } else {
                                            "Panggilan video belum tersedia"
                                        },
                                    )
                                    .clicked()
                                        && !locked_behind_pin
                                    {
                                        if video_ready {
                                            self.start_outgoing_call(
                                                chat_id.clone(),
                                                chat_title.clone(),
                                                true,
                                                is_group,
                                            );
                                        } else {
                                            self.banner_info = Some(
                                                "Panggilan video belum tersedia di WahaDesk (fitur/engine belum mendukung)."
                                                    .to_string(),
                                            );
                                        }
                                    }
                                },
                            );
                        });
                    });
                let (hdr_div, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(hdr_div, 0.0, BORDER_SUBTLE);

                // F4-14: Locked Chat PIN Gate — never render message contents before unlocked!
                if locked_behind_pin {
                    ui.centered_and_justified(|ui| {
                        egui::Frame::new()
                            .fill(BG_ELEVATED)
                            .corner_radius(egui::CornerRadius::same(16))
                            .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .inner_margin(egui::Margin::same(28))
                            .show(ui, |ui| {
                                ui.set_max_width(360.0);
                                ui.vertical_centered(|ui| {
                                    let (ic_r, _) = ui.allocate_exact_size(
                                        egui::vec2(44.0, 44.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().circle_filled(
                                        ic_r.center(),
                                        22.0,
                                        crate::theme::ACTIVE_PILL_BG,
                                    );
                                    paint_icon(
                                        ui,
                                        Icon::Lock,
                                        egui::Rect::from_center_size(
                                            ic_r.center(),
                                            egui::vec2(20.0, 20.0),
                                        ),
                                        ACCENT_GREEN,
                                    );
                                    ui.add_space(10.0);
                                    ui.label(rich_semibold(
                                        "Obrolan Terkunci",
                                        17.0,
                                        TEXT_BRIGHT,
                                    ));
                                    ui.add_space(4.0);
                                    let sync_note = if self.engine_capabilities.appstate_sync {
                                        "Masukkan PIN lokal WahaDesk untuk melihat pesan."
                                    } else {
                                        "Kunci aktif hanya di komputer ini. Masukkan PIN lokal untuk membuka."
                                    };
                                    ui.label(rich_regular(sync_note, 12.5, TEXT_SECONDARY));
                                    ui.add_space(12.0);
                                    let pin_edit = ui.add(
                                        egui::TextEdit::singleline(&mut self.pin_input)
                                            .password(true)
                                            .hint_text("Masukkan PIN (4-8 digit)")
                                            .desired_width(220.0),
                                    );
                                    let enter = pin_edit.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                    if let Some(ref err) = self.pin_error {
                                        ui.add_space(4.0);
                                        ui.label(rich_regular(err, 12.0, ACCENT_DANGER));
                                    }
                                    ui.add_space(10.0);
                                    if self.local_pin_hash.is_none() {
                                        // Tanpa hash PIN tidak ada PIN bawaan:
                                        // paksa buat PIN dulu, jangan terima
                                        // tebakan/fallback apa pun.
                                        ui.label(rich_regular(
                                            "PIN belum dibuat untuk komputer ini. Buat PIN untuk mengelola kunci obrolan.",
                                            12.0,
                                            ACCENT_DANGER,
                                        ));
                                        ui.add_space(6.0);
                                        if ui.button("Buat PIN").clicked() {
                                            self.pin_dialog.pending_lock_chat_id =
                                                Some(chat_id.clone());
                                            self.pin_dialog.open = true;
                                        }
                                    } else if enter
                                        || ui.button("Buka Kunci Obrolan").clicked()
                                    {
                                        let ok = self
                                            .local_pin_hash
                                            .as_deref()
                                            .map(|phc_hash| {
                                                crate::pin_lock::verify_pin_argon2id(
                                                    &self.pin_input,
                                                    phc_hash,
                                                )
                                            })
                                            .unwrap_or(false);
                                        if ok {
                                            self.unlocked_chats.insert(chat_id.clone());
                                            self.pin_input.clear();
                                            self.pin_error = None;
                                            self.focus_composer_pending = true;
                                        } else {
                                            self.pin_error = Some(
                                                "PIN salah. Coba lagi atau ubah PIN di Setelan."
                                                    .into(),
                                            );
                                        }
                                    }
                                });
                            });
                    });
                    return;
                }

                // Reserve space for optional Sticker/Emoji/Attach trays + Selection Bar / Composer
                // Drawer heights follow the same animation progress the
                // composer/sticker drawer render with, so the canvas
                // shrinks/grows smoothly instead of jumping.
                let chat_read_only = self.chat_is_read_only(&chat_id);
                if chat_read_only {
                    self.show_sticker_drawer = false;
                    self.show_attach_menu = false;
                    self.show_emoji_picker = false;
                }
                let sticker_t = anim_bool_asym(
                    ctx,
                    sticker_drawer_anim_id(),
                    self.show_sticker_drawer,
                    DUR_TRAY,
                    DUR_TRAY_EXIT,
                );
                let emoji_t = anim_bool_asym(
                    ctx,
                    emoji_drawer_anim_id(),
                    self.show_emoji_picker,
                    DUR_TRAY,
                    DUR_TRAY_EXIT,
                );
                let attach_t = anim_bool_asym(
                    ctx,
                    attach_drawer_anim_id(),
                    self.show_attach_menu,
                    DUR_TRAY,
                    DUR_TRAY_EXIT,
                );
                let selection_t = anim_bool(
                    ctx,
                    egui::Id::new(("selection_bar", &chat_id)),
                    self.selection_mode,
                    DUR_DRAWER,
                );
                let drawer_h = (284.0 * sticker_t)
                    .max(EMOJI_PICKER_H * emoji_t)
                    .max(374.0 * attach_t);
                // Composer grows upward with multiline text (max ~5 rows).
                let composer_rows = (self.composer_text.matches('\n').count() + 1).clamp(1, 5);
                let composer_h = if self.selection_mode {
                    68.0
                } else {
                    68.0 + (composer_rows - 1) as f32 * 19.0
                        + if self.ambiguous_send_warning || self.reply_target.is_some() {
                            36.0
                        } else {
                            0.0
                        }
                };
                let scroll_h = (ui.available_height() - composer_h - drawer_h).max(120.0);

                let active_acc = self.selected_account_id.clone();
                let own_jid = self
                    .current_account()
                    .and_then(|a| a.me_id.as_deref())
                    .and_then(canonical_user_jid);
                let mut deferred_reply: Option<ReplyTarget> = None;
                let mut deferred_open_dm: Option<(String, String)> = None;
                let mut deferred_dialog: Option<MsgOpsDialog> = None;
                let mut deferred_banner: Option<String> = None;
                let mut deferred_danger_file: Option<String> = None;
                let mut deferred_jump_id: Option<String> = None;
                let mut deferred_enter_select: Option<String> = None;
                let mut deferred_star: Option<(String, bool)> = None;
                let mut deferred_cmds: Vec<AppCommand> = Vec::new();
                // Klik media: buka berkas penuh / coba lagi pratinjau.
                let mut deferred_media_open: Vec<String> = Vec::new();
                let mut deferred_media_retry: Vec<(String, bool)> = Vec::new();

                // Menu konteks pesan: ganti chat / popover lain terbuka /
                // mode pilih / Esc / scroll menutupnya (animasi keluar
                // 100 ms dirender di baris pesan pemiliknya).
                if let Some(mut st) = load_message_menu(ctx) {
                    if st.chat_id != chat_id {
                        store_message_menu(ctx, None);
                    } else if st.closing_since.is_none()
                        && now_secs > st.opened_at
                        && (self.chat_options_open
                            || self.sidebar_menu_open
                            || self.profile_popover_open
                            || self.label_filter_open
                            || self.selection_mode
                            || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                            || ctx.input(|i| i.smooth_scroll_delta.y.abs() > 0.5))
                    {
                        st.closing_since = Some(now_secs);
                        store_message_menu(ctx, Some(st));
                    }
                }

                let unread_banner_idx =
                    compute_unread_banner_index(&self.messages, self.chat_initial_unread);
                let active_highlight_id = self
                    .highlighted_message_id
                    .as_ref()
                    .and_then(|(id, t0)| if (now_secs - *t0) <= 1.5 { Some(id.clone()) } else { None });
                if self.highlighted_message_id.is_some() && active_highlight_id.is_none() {
                    self.highlighted_message_id = None;
                }
                let mut consume_scroll_target = false;
                // Jendela render pesan: hanya N pesan terakhir yang
                // dirender per frame (tombol "Muat pesan lebih lama"
                // memperluasnya). Target lompat/banner unread di luar
                // jendela otomatis memperluas jendela agar tidak hilang.
                let total_msgs = self.messages.len();
                let win_id = egui::Id::new(("wahadesk_msg_window", &chat_id));
                let mut win_shown = ctx.data_mut(|d| {
                    *d.get_temp_mut_or_insert_with::<usize>(
                        win_id,
                        || crate::ui::responsive::MSG_WINDOW_INITIAL,
                    )
                });
                let mut win_need = win_shown;
                if let Some(target) = self.scroll_to_message_id.as_deref() {
                    if let Some(pos) =
                        self.messages.iter().position(|m| m.message_id == target)
                    {
                        win_need = win_need.max(total_msgs - pos);
                    }
                }
                if let Some(banner_idx) = unread_banner_idx {
                    if self.chat_initial_unread > 0 {
                        win_need = win_need.max(total_msgs - banner_idx);
                    }
                }
                if self.pending_window_grow > 0 {
                    win_shown += self.pending_window_grow;
                    self.pending_window_grow = 0;
                    ctx.data_mut(|d| d.insert_temp(win_id, win_shown));
                }
                if win_need != win_shown {
                    win_shown = win_need.max(win_shown);
                    ctx.data_mut(|d| d.insert_temp(win_id, win_shown));
                }
                let win_start =
                    crate::ui::responsive::message_window_start(total_msgs, win_shown);
                let entrance_progress = message_entrance_progress(
                    ctx,
                    &chat_id,
                    &self.messages[win_start..]
                        .iter()
                        .map(|m| m.message_id.clone())
                        .collect::<Vec<_>>(),
                    now_secs,
                );
                // Doodle wallpaper fixed to the canvas (does not scroll).
                let canvas_rect = egui::Rect::from_min_size(
                    ui.cursor().min,
                    egui::vec2(ui.available_width(), scroll_h),
                );
                paint_chat_wallpaper(ui, canvas_rect, self.chat_theme_idx);

                let scroll_out = egui::ScrollArea::vertical()
                    .id_salt(("chat_msgs", &chat_id))
                    .max_height(scroll_h)
                    .auto_shrink([false; 2])
                    .stick_to_bottom(
                        self.scroll_to_message_id.is_none()
                            && (self.conversation_near_bottom
                                || self.awaiting_initial_messages),
                    )
                    .show(ui, |ui| {
                        ui.add_space(14.0);

                        // F4-07: E2EE system pill hanya di awal riwayat
                        // (muatan pesan < 50, termasuk demo), bukan selalu.
                        if self.messages.len() < 50 && !self.messages_has_more {
                            let pill_t = entrance_once(
                                ctx,
                                egui::Id::new(("e2ee_pill", &chat_id)),
                                DUR_POPOVER,
                            );
                            let e2ee_text =
                                "Pesan dan panggilan terenkripsi secara end-to-end.";
                            let text_w =
                                measure_text_width(ctx, e2ee_text, font_regular(11.5));
                            let pill_w = (text_w + 12.0 + 6.0 + 24.0)
                                .min(448.0)
                                .min((ui.available_width() - 32.0).max(200.0));
                            ui.horizontal(|ui| {
                                ui.set_opacity(pill_t);
                                let avail = ui.available_width();
                                ui.add_space(((avail - pill_w) * 0.5).max(16.0));
                                egui::Frame::new()
                                    .fill(BG_DATE_PILL_ALT)
                                    .corner_radius(egui::CornerRadius::same(8))
                                    .inner_margin(egui::Margin::symmetric(12, 6))
                                    .show(ui, |ui| {
                                        ui.set_width(pill_w - 24.0);
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            inline_icon(
                                                ui,
                                                Icon::Lock,
                                                12.0,
                                                egui::Color32::from_rgb(0xFF, 0xD2, 0x79),
                                            );
                                            ui.add(
                                                egui::Label::new(rich_regular(
                                                    e2ee_text,
                                                    11.5,
                                                    egui::Color32::from_rgb(0xFF, 0xD2, 0x79),
                                                ))
                                                .wrap(),
                                            );
                                        });
                                    });
                            });
                        }
                        ui.add_space(12.0);

                        // Kanvas kosong yang jujur: skeleton halus saat
                        // memuat, galat + petunjuk klik ulang saat gagal.
                        // Tidak pernah bubble chat sebelumnya.
                        if self.messages.is_empty() {
                            if let Some(err) = self.messages_load_error.clone() {
                                ui.vertical_centered(|ui| {
                                    ui.label(rich_regular(
                                        format!("Gagal memuat pesan: {err}"),
                                        13.0,
                                        TEXT_SECONDARY,
                                    ));
                                    ui.label(rich_regular(
                                        "Klik chat ini lagi untuk mencoba ulang.",
                                        12.0,
                                        TEXT_SECONDARY,
                                    ));
                                });
                                ui.add_space(12.0);
                            } else if self.awaiting_initial_messages {
                                for (w, h) in [(220.0, 44.0), (300.0, 44.0), (180.0, 44.0)] {
                                    ui.horizontal(|ui| {
                                        ui.add_space(24.0);
                                        let (r, _) = ui.allocate_exact_size(
                                            egui::vec2(w, h),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().rect_filled(
                                            r,
                                            10.0,
                                            fade(BG_HOVER_SUBTLE, 0.55),
                                        );
                                    });
                                    ui.add_space(8.0);
                                }
                            }
                        }

                        let max_bubble_w = (ui.available_width() * 0.66).clamp(240.0, BUBBLE_MAX_W);
                        let is_multi_party = is_group || is_channel;
                        let mut last_date: Option<chrono::NaiveDate> = None;

                        if win_start == 0
                            && (self.older_loading
                                || self.older_error.is_some()
                                || self.messages_has_more)
                            && !self.messages.is_empty()
                        {
                            ui.vertical_centered(|ui| {
                                if self.older_loading {
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.label(rich_regular(
                                            "Memuat pesan lebih lama...",
                                            12.5,
                                            TEXT_SECONDARY,
                                        ));
                                    });
                                } else if let Some(err) = self.older_error.clone() {
                                    ui.label(rich_regular(
                                        format!("Gagal memuat pesan lebih lama: {err}"),
                                        12.5,
                                        TEXT_SECONDARY,
                                    ));
                                    if ui.button("Coba lagi memuat pesan lebih lama").clicked() {
                                        if let (Some(acc_id), Some(first)) = (
                                            self.selected_account_id.clone(),
                                            self.messages.first().cloned(),
                                        ) {
                                            self.older_loading = true;
                                            self.older_error = None;
                                            deferred_cmds.push(AppCommand::LoadOlderMessages {
                                                account_id: acc_id,
                                                chat_id: chat_id.clone(),
                                                before_ts: first.timestamp,
                                                before_id: first.message_id.clone(),
                                                loaded_count: self.messages.len(),
                                            });
                                        }
                                    }
                                } else if self.messages_has_more {
                                    let label = match self.messages_total {
                                        Some(total) => format!(
                                            "Muat pesan lebih lama ({} dari {} pesan termuat)",
                                            self.messages.len(),
                                            total
                                        ),
                                        None => "Muat pesan lebih lama".to_string(),
                                    };
                                    if ui.button(label).clicked() {
                                        if let (Some(acc_id), Some(first)) = (
                                            self.selected_account_id.clone(),
                                            self.messages.first().cloned(),
                                        ) {
                                            self.older_loading = true;
                                            deferred_cmds.push(AppCommand::LoadOlderMessages {
                                                account_id: acc_id,
                                                chat_id: chat_id.clone(),
                                                before_ts: first.timestamp,
                                                before_id: first.message_id.clone(),
                                                loaded_count: self.messages.len(),
                                            });
                                        }
                                    }
                                }
                            });
                            ui.add_space(8.0);
                        }

                        if win_start > 0 {
                            ui.vertical_centered(|ui| {
                                let resp = ui.button(format!(
                                    "Muat pesan lebih lama ({win_start} pesan tersembunyi)"
                                ));
                                crate::ui::responsive::a11y(
                                    &resp,
                                    egui::WidgetType::Button,
                                    format!(
                                        "Muat pesan lebih lama, {win_start} pesan tersembunyi"
                                    ),
                                    None,
                                );
                                crate::ui::responsive::focus_ring(ui, &resp, 8.0, 0.0);
                                if resp.clicked() {
                                    ctx.data_mut(|d| {
                                        d.insert_temp(
                                            win_id,
                                            win_shown
                                                + crate::ui::responsive::MSG_WINDOW_STEP,
                                        )
                                    });
                                    // Jangkar: tetap di pesan pertama yang
                                    // tadi terlihat setelah jendela meluas.
                                    if let Some(first) = self.messages.get(win_start) {
                                        self.scroll_to_message_id =
                                            Some(first.message_id.clone());
                                    }
                                }
                            });
                            ui.add_space(8.0);
                        }

                        for msg_idx in win_start..self.messages.len() {
                            let msg = &self.messages[msg_idx];

                            // F4-07: Date divider pill when calendar day changes
                            let msg_date = Local
                                .timestamp_opt(msg.timestamp, 0)
                                .single()
                                .map(|dt| dt.date_naive());
                            if msg_date.is_some() && msg_date != last_date {
                                last_date = msg_date;
                                let pill_lbl = format_date_pill(msg.timestamp, today);
                                if !pill_lbl.is_empty() {
                                    ui.add_space(6.0);
                                    let pill_t = entrance_once(
                                        ctx,
                                        egui::Id::new(("date_pill", &chat_id, &pill_lbl)),
                                        DUR_POPOVER,
                                    );
                                    let pill_w = measure_text_width(
                                        ctx,
                                        &pill_lbl,
                                        crate::theme::font_medium(11.5),
                                    ) + 24.0;
                                    ui.horizontal(|ui| {
                                        ui.set_opacity(pill_t);
                                        let avail = ui.available_width();
                                        ui.add_space(((avail - pill_w) * 0.5).max(16.0));
                                        egui::Frame::new()
                                            .fill(BG_DATE_PILL_ALT)
                                            .corner_radius(egui::CornerRadius::same(8))
                                            .inner_margin(egui::Margin::symmetric(12, 4))
                                            .show(ui, |ui| {
                                                ui.set_min_height(16.0);
                                                ui.label(rich_medium(
                                                    &pill_lbl,
                                                    11.5,
                                                    TEXT_SECONDARY,
                                                ));
                                            });
                                    });
                                    ui.add_space(10.0);
                                }
                            }

                            // F4-07: Unread messages divider banner
                            if unread_banner_idx == Some(msg_idx) && self.chat_initial_unread > 0 {
                                ui.add_space(4.0);
                                let banner_t = entrance_once(
                                    ctx,
                                    egui::Id::new(("unread_banner", &chat_id, msg_idx)),
                                    DUR_POPOVER,
                                );
                                // Band inset 20px, fill #121313, radius 12
                                // (bukan full-bleed putih 4%).
                                egui::Frame::new()
                                    .inner_margin(egui::Margin {
                                        left: 20,
                                        right: 20,
                                        top: 0,
                                        bottom: 0,
                                    })
                                    .show(ui, |ui| {
                                        egui::Frame::new()
                                            .fill(egui::Color32::from_rgb(0x12, 0x13, 0x13))
                                            .corner_radius(egui::CornerRadius::same(12))
                                            .inner_margin(egui::Margin::symmetric(16, 6))
                                            .show(ui, |ui| {
                                                ui.set_opacity(banner_t);
                                                ui.set_width(ui.available_width());
                                                ui.horizontal(|ui| {
                                                    let pill_txt = format!(
                                                        "{} pesan belum dibaca",
                                                        self.chat_initial_unread
                                                    );
                                                    let avail = ui.available_width();
                                                    let est_w = measure_text_width(
                                                        ctx,
                                                        &pill_txt,
                                                        crate::theme::font_medium(12.0),
                                                    ) + 28.0;
                                                    ui.add_space(
                                                        ((avail - est_w) * 0.5).max(8.0),
                                                    );
                                                    egui::Frame::new()
                                                        .fill(BG_DATE_PILL_ALT)
                                                        .corner_radius(
                                                            egui::CornerRadius::same(14),
                                                        )
                                                        .inner_margin(
                                                            egui::Margin::symmetric(14, 5),
                                                        )
                                                        .show(ui, |ui| {
                                                            ui.label(rich_medium(
                                                                &pill_txt,
                                                                12.0,
                                                                TEXT_PRIMARY,
                                                            ));
                                                        });
                                                    if self.feature_flags.assistant
                                                        && ui.small_button("Ringkas").clicked()
                                                    {
                                                        // Akses field langsung (bukan
                                                        // method) agar tidak bentrok
                                                        // borrow pesan yang sedang
                                                        // dirender.
                                                        self.assistant_ui.queued_summary = Some(
                                                            crate::ui::assistant::PendingSummary {
                                                                prompt: "Ringkas obrolan ini: keputusan, pertanyaan terbuka, tugas, dan tenggat.".into(),
                                                                scope: crate::ui::assistant::SummaryScope::ActiveChat,
                                                                chat_id: self.selected_chat_id.clone(),
                                                            },
                                                        );
                                                        self.nav_tab =
                                                            crate::ui::NavTab::Assistant;
                                                    }

                                                });
                                            });
                                    });
                                ui.add_space(8.0);
                            }

                            // F4-08: <5 min message grouping (spacing 3px vs 12px)
                            let is_continuation = msg_idx > win_start
                                && unread_banner_idx != Some(msg_idx)
                                && should_group_messages(&self.messages[msg_idx - 1], msg);
                            let entrance_t = entrance_progress
                                .get(msg_idx - win_start)
                                .copied()
                                .unwrap_or(1.0);
                            if msg_idx > win_start {
                                ui.add_space(if is_continuation { 3.0 } else { 12.0 });
                            }
                            // New message slides up 8px while fading in.
                            if entrance_t < 1.0 {
                                ui.add_space((1.0 - entrance_t) * 8.0);
                            }

                            let is_out = msg.direction == MessageDirection::Outbound;
                            let mut text = if msg.is_revoked {
                                "Pesan ini dihapus".to_string()
                            } else if msg.msg_type == "contact" {
                                // Sembunyikan blok vCard mentah dari bubble.
                                msg.body
                                    .split("\nBEGIN:VCARD")
                                    .next()
                                    .unwrap_or(&msg.body)
                                    .to_string()
                            } else {
                                msg.body.clone()
                            };
                            if !msg.is_revoked && msg.is_forwarded {
                                text = format!("Diteruskan\n{text}");
                            }
                            if !msg.is_revoked
                                && msg
                                    .pinned_until
                                    .map(|t| t > chrono::Utc::now().timestamp())
                                    .unwrap_or(false)
                            {
                                text = format!("[Tersemat]\n{text}");
                            }
                            if msg.is_edited && !msg.is_revoked {
                                text.push_str(" (diedit)");
                            }
                            let time_str = format_short_time_with_today(msg.timestamp, today);
                            let bubble_fill = if is_out { BG_BUBBLE_OUT } else { BG_BUBBLE_IN };
                            let corners = bubble_corner_radius(is_out, is_continuation);

                            // Sanitize legacy digit/LID sender identity.
                            let sender_jid_ref = msg.sender_jid.as_deref().unwrap_or("");
                            let sender_display = match msg.sender_name.as_deref() {
                                Some(name)
                                    if !wahadesk_core::is_placeholder_name(
                                        name,
                                        sender_jid_ref,
                                    ) =>
                                {
                                    name.to_string()
                                }
                                _ => wahadesk_core::format_phone_from_jid(sender_jid_ref)
                                    .unwrap_or_else(|| {
                                        if sender_jid_ref.is_empty() {
                                            chat_title.clone()
                                        } else {
                                            wahadesk_core::display_label_for_jid(
                                                sender_jid_ref,
                                            )
                                        }
                                    }),
                            };
                            let phone_display = msg
                                .sender_phone
                                .as_deref()
                                .filter(|ph| {
                                    *ph != sender_display
                                        && !(wahadesk_core::is_lid_jid(sender_jid_ref)
                                            && ph
                                                .chars()
                                                .filter(|c| c.is_ascii_digit())
                                                .collect::<String>()
                                                == wahadesk_core::jid_user(sender_jid_ref))
                                })
                                .map(str::to_string);

                            // Sender avatars are still fetched for the group
                            // info drawer, but no longer drawn beside the
                            // bubble (D1: WhatsApp Web has no side avatar).
                            if is_multi_party && !is_out {
                                if let (Some(ref acc_id), Some(ref sjid)) =
                                    (&active_acc, &msg.sender_jid)
                                {
                                    if !self.avatar_textures.contains_key(sjid)
                                        && self.avatar_requested.insert(sjid.clone())
                                    {
                                        deferred_cmds.push(AppCommand::FetchAvatar {
                                            account_id: acc_id.clone(),
                                            chat_id: sjid.clone(),
                                        });
                                    }
                                }
                            }

                            let is_highlighted =
                                active_highlight_id.as_deref() == Some(msg.message_id.as_str());
                            let row_bg = if is_highlighted {
                                rgba_const(0x21, 0xC0, 0x63, 64)
                            } else {
                                egui::Color32::TRANSPARENT
                            };

                            // Caption actually shown (media placeholders hidden).
                            let media_kind = MediaKind::from_msg_type(
                                &msg.msg_type,
                                &msg.body,
                                msg.mime_type.as_deref(),
                            );
                            let has_tex = self.media_textures.contains_key(&msg.message_id);
                            let clean_caption: String = if msg.msg_type == "document"
                                && msg.file_name.as_deref() == Some(msg.body.as_str())
                            {
                                String::new()
                            } else if media_kind.is_visual() {
                                media_caption(&msg.msg_type, &text)
                            } else {
                                text.clone()
                            };

                            let media_display_size =
                                self.media_textures.get(&msg.message_id).map(|tex| {
                                    let sz = tex.size_vec2();
                                    let (max_w, max_h) = if media_kind == MediaKind::Sticker {
                                        (148.0_f32, 148.0_f32)
                                    } else {
                                        (320.0_f32, 340.0_f32)
                                    };
                                    // Thumbnail JPEG kecil tetap ditampilkan
                                    // seukuran pratinjau WhatsApp, bukan
                                    // sekecil resolusi thumbnail-nya.
                                    let mut scale = (max_w / sz.x.max(1.0))
                                        .min(max_h / sz.y.max(1.0));
                                    if media_kind == MediaKind::Sticker {
                                        scale = scale.min(1.0);
                                    }
                                    sz * scale
                                });

                            // ---- Real galley measurement (C2-1) ----
                            let max_content_w = (max_bubble_w - 2.0 * BUBBLE_PAD_X).max(120.0);
                            let header_needed = is_multi_party && !is_out && !is_continuation;
                            let phone_w = if header_needed {
                                phone_display
                                    .as_deref()
                                    .map(|ph| measure_text_width(ctx, ph, font_regular(11.0)))
                                    .unwrap_or(0.0)
                            } else {
                                0.0
                            };
                            let header_w = if header_needed {
                                let name_w = measure_text_width(
                                    ctx,
                                    &format!("~ {sender_display}"),
                                    font_semibold(12.5),
                                );
                                (name_w + if phone_w > 0.0 { phone_w + 24.0 } else { 0.0 })
                                    .min(max_content_w)
                            } else {
                                0.0
                            };
                            let quote_w = match msg.quoted_body.as_deref() {
                                Some(qb) => {
                                    let qname_w = measure_text_width(
                                        ctx,
                                        msg.quoted_sender.as_deref().unwrap_or("Pesan dibalas"),
                                        font_semibold(12.0),
                                    );
                                    let qbody_flat: String = qb
                                        .split_whitespace()
                                        .collect::<Vec<_>>()
                                        .join(" ")
                                        .chars()
                                        .take(240)
                                        .collect();
                                    let qbody_w = measure_text_width(
                                        ctx,
                                        &qbody_flat,
                                        font_regular(12.0),
                                    )
                                    .min(380.0);
                                    (qname_w.max(qbody_w) + 24.0).min(max_content_w)
                                }
                                None => 0.0,
                            };
                            let doc_w = if msg.msg_type == "document" {
                                336.0_f32
                            } else {
                                0.0
                            };
                            let media_w = media_display_size.map(|s| s.x).unwrap_or(0.0);
                            // Kartu placeholder pratinjau (loading/gagal/idle)
                            // seukuran thumbnail agar bubble tidak melompat.
                            let button_w = if !has_tex && media_kind.is_visual() {
                                if media_kind == MediaKind::Sticker {
                                    180.0
                                } else {
                                    320.0
                                }
                            } else if !has_tex && msg.msg_type == "audio" {
                                210.0
                            } else {
                                0.0
                            };
                            let text_measure = cached_text_measure(
                                ctx,
                                &msg.message_id,
                                &clean_caption,
                                max_content_w,
                            );
                            let meta_w =
                                meta_cluster_width(ctx, &time_str, is_out, msg.is_starred);
                            let other_w = header_w.max(quote_w).max(doc_w).max(media_w).max(button_w);
                            let (content_w, placement) = bubble_content_width(
                                text_measure.widest_row,
                                text_measure.last_row,
                                meta_w,
                                other_w,
                                max_content_w,
                            );
                            // No caption: timestamp gets its own row under media.
                            let placement = if clean_caption.is_empty() {
                                MetaPlacement::Drop
                            } else {
                                placement
                            };

                            // Dihitung sebelum closure baris: method &self di dalam
                            // closure akan menangkap seluruh *self dan bentrok dengan
                            // borrow msg dari self.messages (E0502).
                            let preview_state = self.media_preview_state(&msg.message_id);

                            let row_resp = egui::Frame::new()
                                .fill(row_bg)
                                .inner_margin(egui::Margin::symmetric(20, 1))
                                .show(ui, |ui| {
                                    ui.set_opacity(entrance_t);
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        // F4-13: Message selection checkbox
                                        if self.selection_mode {
                                            let mut checked = self
                                                .selected_message_ids
                                                .contains(&msg.message_id);
                                            if ui.checkbox(&mut checked, "").changed() {
                                                if checked {
                                                    self.selected_message_ids
                                                        .insert(msg.message_id.clone());
                                                } else {
                                                    self.selected_message_ids
                                                        .remove(&msg.message_id);
                                                }
                                            }
                                            ui.add_space(6.0);
                                        }

                                        let align = if is_out {
                                            egui::Layout::right_to_left(egui::Align::Min)
                                        } else {
                                            egui::Layout::left_to_right(egui::Align::Min)
                                        };
                                        ui.with_layout(align, |ui| {
                                            ui.vertical(|ui| {
                                                ui.spacing_mut().item_spacing.y = 0.0;
                                                let frame_resp = egui::Frame::new()
                                                    .fill(bubble_fill)
                                                    .corner_radius(corners)
                                                    .shadow(egui::epaint::Shadow {
                                                        offset: [0, 1],
                                                        blur: 3,
                                                        spread: 0,
                                                        color: egui::Color32::from_rgba_unmultiplied(
                                                            0, 0, 0, 56,
                                                        ),
                                                    })
                                                    .inner_margin(egui::Margin::symmetric(
                                                        BUBBLE_PAD_X as i8,
                                                        7,
                                                    ))
                                                    .show(ui, |ui| {
                                                        ui.set_width(content_w);
                                                        ui.set_max_width(content_w);
                                                        ui.vertical(|ui| {
                                                            ui.spacing_mut().item_spacing.y = 0.0;
                                                            // Sender header (first of group only)
                                                            if header_needed {
                                                                let s_color = sender_name_color(
                                                                    &sender_display,
                                                                );
                                                                let name_max = (content_w
                                                                    - phone_w
                                                                    - if phone_w > 0.0 {
                                                                        24.0
                                                                    } else {
                                                                        0.0
                                                                    })
                                                                .max(40.0);
                                                                let name_disp = ellipsis_to_width(
                                                                    ctx,
                                                                    &format!(
                                                                        "~ {sender_display}"
                                                                    ),
                                                                    font_semibold(12.5),
                                                                    name_max,
                                                                );
                                                                ui.horizontal(|ui| {
                                                                    ui.spacing_mut()
                                                                        .item_spacing
                                                                        .x = 0.0;
                                                                    ui.add(
                                                                        egui::Label::new(
                                                                            rich_semibold(
                                                                                name_disp, 12.5,
                                                                                s_color,
                                                                            ),
                                                                        )
                                                                        .truncate(),
                                                                    )
                                                                    .on_hover_text(
                                                                        &sender_display,
                                                                    );
                                                                    if let Some(ref phone) =
                                                                        phone_display
                                                                    {
                                                                        ui.with_layout(
                                                                            egui::Layout::right_to_left(
                                                                                egui::Align::Center,
                                                                            ),
                                                                            |ui| {
                                                                                ui.label(
                                                                                    rich_regular(
                                                                                        phone, 11.0,
                                                                                        TEXT_MUTED,
                                                                                    ),
                                                                                );
                                                                            },
                                                                        );
                                                                    }
                                                                });
                                                                ui.add_space(3.0);
                                                            }

                                                            // Quote card: 4px bar, black 20%, r6,
                                                            // name/body 12px, body max 2 rows.
                                                            if let Some(ref q_body) =
                                                                msg.quoted_body
                                                            {
                                                                let q_sender = msg
                                                                    .quoted_sender
                                                                    .as_deref()
                                                                    .unwrap_or("Pesan dibalas");
                                                                let q_color =
                                                                    sender_name_color(q_sender);
                                                                let q_inner_w =
                                                                    (content_w - 24.0).max(60.0);
                                                                let q_name_disp =
                                                                    ellipsis_to_width(
                                                                        ctx,
                                                                        q_sender,
                                                                        font_semibold(12.0),
                                                                        q_inner_w,
                                                                    );
                                                                let q_body_disp =
                                                                    truncate_to_max_rows(
                                                                        ctx,
                                                                        q_body,
                                                                        font_regular(12.0),
                                                                        q_inner_w,
                                                                        2,
                                                                    );
                                                                let q_frame = egui::Frame::new()
                                                                    .fill(BG_QUOTE_IN)
                                                                    .corner_radius(
                                                                        egui::CornerRadius::same(6),
                                                                    )
                                                                    .inner_margin(egui::Margin {
                                                                        left: 16,
                                                                        right: 8,
                                                                        top: 5,
                                                                        bottom: 5,
                                                                    })
                                                                    .show(ui, |ui| {
                                                                        ui.set_width(q_inner_w);
                                                                        ui.vertical(|ui| {
                                                                            ui.spacing_mut()
                                                                                .item_spacing
                                                                                .y = 1.0;
                                                                            ui.add(
                                                                                egui::Label::new(
                                                                                    rich_semibold(
                                                                                        q_name_disp,
                                                                                        12.0,
                                                                                        q_color,
                                                                                    ),
                                                                                )
                                                                                .truncate(),
                                                                            );
                                                                            ui.add(
                                                                                egui::Label::new(
                                                                                    rich_regular(
                                                                                        q_body_disp,
                                                                                        12.0,
                                                                                        TEXT_SECONDARY,
                                                                                    ),
                                                                                )
                                                                                .wrap(),
                                                                            );
                                                                        });
                                                                    });
                                                                // 4px sender-coloured bar, full height.
                                                                let qr = q_frame.response.rect;
                                                                ui.painter().rect_filled(
                                                                    egui::Rect::from_min_max(
                                                                        qr.min,
                                                                        egui::pos2(
                                                                            qr.left() + 4.0,
                                                                            qr.bottom(),
                                                                        ),
                                                                    ),
                                                                    egui::CornerRadius {
                                                                        nw: 6,
                                                                        ne: 0,
                                                                        sw: 6,
                                                                        se: 0,
                                                                    },
                                                                    q_color,
                                                                );
                                                                let q_resp = q_frame
                                                                    .response
                                                                    .interact(egui::Sense::click())
                                                                    .on_hover_text(
                                                                        "Ke pesan asli",
                                                                    );
                                                                if q_resp.hovered() {
                                                                    ui.ctx().set_cursor_icon(
                                                                        egui::CursorIcon::PointingHand,
                                                                    );
                                                                }
                                                                if q_resp.clicked() {
                                                                    if let Some(ref qid) =
                                                                        msg.quoted_id
                                                                    {
                                                                        deferred_jump_id =
                                                                            Some(qid.clone());
                                                                    }
                                                                }
                                                                ui.add_space(4.0);
                                                            }

                                                            // Media / Document / Audio cards
                                                            if msg.msg_type == "document" {
                                                                if render_document_card(
                                                                    ui,
                                                                    msg,
                                                                    (content_w - 20.0).max(120.0),
                                                                ) {
                                                                    let fname = msg
                                                                        .file_name
                                                                        .as_deref()
                                                                        .unwrap_or(msg.body.as_str());
                                                                    if is_dangerous_executable_ext(
                                                                        fname,
                                                                    ) {
                                                                        deferred_danger_file =
                                                                            Some(fname.to_string());
                                                                    } else if let Some(ref acc_id) =
                                                                        active_acc
                                                                    {
                                                                        deferred_cmds.push(
                                                                            AppCommand::FetchMedia {
                                                                                account_id: acc_id
                                                                                    .clone(),
                                                                                message_id: msg
                                                                                    .message_id
                                                                                    .clone(),
                                                                                open_after: true,
                                                                                thumb_only: false,
                                                                            },
                                                                        );
                                                                    }
                                                                }
                                                                ui.add_space(4.0);
                                                            } else if media_kind.is_visual() {
                                                                let is_opening = self
                                                                    .media_opening
                                                                    .contains(&msg.message_id);
                                                                let open_error = self
                                                                    .media_open_errors
                                                                    .get(&msg.message_id)
                                                                    .cloned();
                                                                if let Some(tex) = self
                                                                    .media_textures
                                                                    .get(&msg.message_id)
                                                                    .cloned()
                                                                {
                                                                    let draw_sz =
                                                                        media_display_size
                                                                            .unwrap_or_else(|| {
                                                                                tex.size_vec2()
                                                                            });
                                                                    // Jaga rasio aspek di dalam
                                                                    // lebar bubble & tinggi maks.
                                                                    let fit_scale = (content_w
                                                                        / draw_sz.x.max(1.0))
                                                                    .min(
                                                                        360.0
                                                                            / draw_sz.y.max(1.0),
                                                                    )
                                                                    .min(1.0);
                                                                    let fit_sz = draw_sz * fit_scale;
                                                                    let img_resp = ui.add(
                                                                        egui::Image::new((
                                                                            tex.id(),
                                                                            fit_sz,
                                                                        ))
                                                                        .corner_radius(6.0)
                                                                        .sense(egui::Sense::click()),
                                                                    );
                                                                    let rect = img_resp.rect;
                                                                    if img_resp.hovered()
                                                                        && !self.selection_mode
                                                                    {
                                                                        ui.ctx().set_cursor_icon(
                                                                            egui::CursorIcon::PointingHand,
                                                                        );
                                                                        ui.painter().rect_filled(
                                                                            rect,
                                                                            6.0,
                                                                            rgba_const(
                                                                                255, 255, 255, 18,
                                                                            ),
                                                                        );
                                                                    }
                                                                    // Overlay putar + durasi/GIF
                                                                    // di atas thumbnail.
                                                                    if matches!(
                                                                        media_kind,
                                                                        MediaKind::Video
                                                                            | MediaKind::Gif
                                                                    ) {
                                                                        let center = rect.center();
                                                                        ui.painter().circle_filled(
                                                                            center,
                                                                            26.0,
                                                                            rgba_const(
                                                                                11, 12, 12, 150,
                                                                            ),
                                                                        );
                                                                        let tri = vec![
                                                                            egui::pos2(
                                                                                center.x - 7.0,
                                                                                center.y - 11.0,
                                                                            ),
                                                                            egui::pos2(
                                                                                center.x - 7.0,
                                                                                center.y + 11.0,
                                                                            ),
                                                                            egui::pos2(
                                                                                center.x + 12.0,
                                                                                center.y,
                                                                            ),
                                                                        ];
                                                                        ui.painter().add(
                                                                            egui::Shape::convex_polygon(
                                                                                tri,
                                                                                TEXT_BRIGHT,
                                                                                egui::Stroke::NONE,
                                                                            ),
                                                                        );
                                                                        let badge = if media_kind
                                                                            == MediaKind::Gif
                                                                        {
                                                                            match format_media_duration(
                                                                                msg.duration_s,
                                                                            ) {
                                                                                Some(d) => {
                                                                                    format!("GIF · {d}")
                                                                                }
                                                                                None => {
                                                                                    "GIF".to_string()
                                                                                }
                                                                            }
                                                                        } else {
                                                                            format_media_duration(
                                                                                msg.duration_s,
                                                                            )
                                                                            .unwrap_or_default()
                                                                        };
                                                                        if !badge.is_empty() {
                                                                            let badge_w =
                                                                                measure_text_width(
                                                                                    ctx,
                                                                                    &badge,
                                                                                    font_regular(11.0),
                                                                                ) + 14.0;
                                                                            let pill =
                                                                                egui::Rect::from_min_size(
                                                                                    egui::pos2(
                                                                                        rect.left() + 8.0,
                                                                                        rect.bottom() - 28.0,
                                                                                    ),
                                                                                    egui::vec2(badge_w, 20.0),
                                                                                );
                                                                            ui.painter()
                                                                                .rect_filled(
                                                                                    pill,
                                                                                    10.0,
                                                                                    rgba_const(
                                                                                        11, 12, 12, 170,
                                                                                    ),
                                                                                );
                                                                            ui.painter().text(
                                                                                pill.center(),
                                                                                egui::Align2::CENTER_CENTER,
                                                                                &badge,
                                                                                font_regular(11.0),
                                                                                TEXT_BRIGHT,
                                                                            );
                                                                        }
                                                                    }
                                                                    if is_opening {
                                                                        ui.painter().rect_filled(
                                                                            rect,
                                                                            6.0,
                                                                            rgba_const(11, 12, 12, 110),
                                                                        );
                                                                        ui.painter().text(
                                                                            rect.center(),
                                                                            egui::Align2::CENTER_CENTER,
                                                                            "Mengunduh media penuh…",
                                                                            font_semibold(12.5),
                                                                            TEXT_BRIGHT,
                                                                        );
                                                                        ui.ctx().request_repaint();
                                                                    }
                                                                    if img_resp.clicked()
                                                                        && !self.selection_mode
                                                                        && !is_opening
                                                                    {
                                                                        deferred_media_open.push(
                                                                            msg.message_id.clone(),
                                                                        );
                                                                    }
                                                                    if let Some(err) = open_error {
                                                                        ui.add_space(4.0);
                                                                        ui.add(
                                                                            egui::Label::new(
                                                                                rich_regular(
                                                                                    &err,
                                                                                    11.5,
                                                                                    ACCENT_DANGER,
                                                                                ),
                                                                            )
                                                                            .wrap(),
                                                                        );
                                                                        if ui
                                                                            .small_button(
                                                                                "Coba lagi unduh penuh",
                                                                            )
                                                                            .clicked()
                                                                            && !self.selection_mode
                                                                        {
                                                                            deferred_media_open
                                                                                .push(
                                                                                    msg.message_id
                                                                                        .clone(),
                                                                                );
                                                                        }
                                                                    }
                                                                } else {
                                                                    // Placeholder: loading / gagal /
                                                                    // belum dimuat. Klik = muat /
                                                                    // coba lagi pratinjau.
                                                                    let card_h = if media_kind
                                                                        == MediaKind::Sticker
                                                                    {
                                                                        140.0
                                                                    } else if preview_state
                                                                        .error()
                                                                        .is_some()
                                                                    {
                                                                        196.0
                                                                    } else {
                                                                        180.0
                                                                    };
                                                                    let (card_rect, card_resp) = ui
                                                                        .allocate_exact_size(
                                                                            egui::vec2(
                                                                                content_w, card_h,
                                                                            ),
                                                                            egui::Sense::click(),
                                                                        );
                                                                    ui.painter().rect_filled(
                                                                        card_rect,
                                                                        6.0,
                                                                        rgba_const(0, 0, 0, 64),
                                                                    );
                                                                    if card_resp.hovered()
                                                                        && !self.selection_mode
                                                                        && !preview_state
                                                                            .is_loading()
                                                                    {
                                                                        ui.ctx().set_cursor_icon(
                                                                            egui::CursorIcon::PointingHand,
                                                                        );
                                                                    }
                                                                    let mut retry_clicked = false;
                                                                    let mut full_clicked = false;
                                                                    ui.scope_builder(
                                                                        egui::UiBuilder::new()
                                                                            .max_rect(
                                                                                card_rect
                                                                                    .shrink(12.0),
                                                                            ),
                                                                        |ui| {
                                                                            ui.vertical_centered(
                                                                                |ui| {
                                                                                    ui.add_space(18.0);
                                                                                    inline_icon(
                                                                                        ui,
                                                                                        if matches!(
                                                                                            media_kind,
                                                                                            MediaKind::Video
                                                                                                | MediaKind::Gif
                                                                                        ) {
                                                                                            Icon::Video
                                                                                        } else {
                                                                                            Icon::Media
                                                                                        },
                                                                                        30.0,
                                                                                        TEXT_SECONDARY,
                                                                                    );
                                                                                    ui.add_space(6.0);
                                                                                    let title = match media_kind {
                                                                                        MediaKind::Video => {
                                                                                            match format_media_duration(msg.duration_s) {
                                                                                                Some(d) => format!("Video · {d}"),
                                                                                                None => "Video".to_string(),
                                                                                            }
                                                                                        }
                                                                                        MediaKind::Gif => {
                                                                                            match format_media_duration(msg.duration_s) {
                                                                                                Some(d) => format!("GIF · {d}"),
                                                                                                None => "GIF".to_string(),
                                                                                            }
                                                                                        }
                                                                                        other => other.label().to_string(),
                                                                                    };
                                                                                    ui.label(rich_semibold(
                                                                                        &title,
                                                                                        13.0,
                                                                                        TEXT_PRIMARY,
                                                                                    ));
                                                                                    ui.add_space(4.0);
                                                                                    match &preview_state {
                                                                                        MediaPreviewState::Loading => {
                                                                                            ui.spinner();
                                                                                            ui.label(rich_regular(
                                                                                                "Memuat pratinjau…",
                                                                                                12.0,
                                                                                                TEXT_SECONDARY,
                                                                                            ));
                                                                                        }
                                                                                        MediaPreviewState::Failed(err) => {
                                                                                            ui.add(
                                                                                                egui::Label::new(rich_regular(
                                                                                                    err,
                                                                                                    11.5,
                                                                                                    ACCENT_DANGER,
                                                                                                ))
                                                                                                .wrap(),
                                                                                            );
                                                                                            ui.add_space(6.0);
                                                                                            ui.horizontal(|ui| {
                                                                                                if ui.small_button("Coba lagi").clicked() {
                                                                                                    retry_clicked = true;
                                                                                                }
                                                                                                if ui.small_button("Unduh penuh").clicked() {
                                                                                                    full_clicked = true;
                                                                                                }
                                                                                            });
                                                                                        }
                                                                                        _ => {
                                                                                            ui.label(rich_regular(
                                                                                                "Ketuk untuk memuat pratinjau",
                                                                                                12.0,
                                                                                                TEXT_SECONDARY,
                                                                                            ));
                                                                                        }
                                                                                    }
                                                                                },
                                                                            );
                                                                        },
                                                                    );
                                                                    if !self.selection_mode {
                                                                        if full_clicked {
                                                                            deferred_media_open.push(
                                                                                msg.message_id.clone(),
                                                                            );
                                                                        } else if retry_clicked
                                                                            || (card_resp.clicked()
                                                                                && !preview_state
                                                                                    .is_loading())
                                                                        {
                                                                            deferred_media_retry.push((
                                                                                msg.message_id.clone(),
                                                                                media_kind
                                                                                    .thumb_only_for_preview(),
                                                                            ));
                                                                        }
                                                                    }
                                                                }
                                                                ui.add_space(4.0);
                                                            } else if msg.msg_type == "audio"
                                                                && ui
                                                                    .button(match format_media_duration(
                                                                        msg.duration_s,
                                                                    ) {
                                                                        Some(d) => format!(
                                                                            "Putar Voice Note ({d})"
                                                                        ),
                                                                        None => "Putar Voice Note / Audio"
                                                                            .to_string(),
                                                                    })
                                                                    .clicked()
                                                            {
                                                                if let Some(ref acc_id) =
                                                                    active_acc
                                                                {
                                                                    deferred_cmds.push(
                                                                        AppCommand::FetchMedia {
                                                                            account_id: acc_id
                                                                                .clone(),
                                                                            message_id: msg
                                                                                .message_id
                                                                                .clone(),
                                                                            open_after: true,
                                                                            thumb_only: false,
                                                                        },
                                                                    );
                                                                }
                                                            }

                                                            // Caption/text + floating timestamp
                                                            if !clean_caption.is_empty() {
                                                                let text_rect =
                                                                    render_rich_message_text(
                                                                        ui,
                                                                        &clean_caption,
                                                                        ctx,
                                                                        content_w,
                                                                    );
                                                                if placement
                                                                    == MetaPlacement::Float
                                                                {
                                                                    paint_meta_cluster(
                                                                        ui,
                                                                        egui::pos2(
                                                                            text_rect.left()
                                                                                + content_w,
                                                                            text_rect.bottom()
                                                                                - 1.0,
                                                                        ),
                                                                        &time_str,
                                                                        is_out,
                                                                        msg.ack,
                                                                        msg.is_starred,
                                                                        TEXT_MUTED,
                                                                        1.0,
                                                                    );
                                                                } else {
                                                                    ui.add_space(2.0);
                                                                    let (mr, _) = ui
                                                                        .allocate_exact_size(
                                                                            egui::vec2(
                                                                                content_w,
                                                                                META_ROW_H,
                                                                            ),
                                                                            egui::Sense::hover(),
                                                                        );
                                                                    paint_meta_cluster(
                                                                        ui,
                                                                        mr.right_bottom(),
                                                                        &time_str,
                                                                        is_out,
                                                                        msg.ack,
                                                                        msg.is_starred,
                                                                        TEXT_MUTED,
                                                                        1.0,
                                                                    );
                                                                }
                                                            } else {
                                                                ui.add_space(2.0);
                                                                let (mr, _) = ui
                                                                    .allocate_exact_size(
                                                                        egui::vec2(
                                                                            content_w,
                                                                            META_ROW_H,
                                                                        ),
                                                                        egui::Sense::hover(),
                                                                    );
                                                                paint_meta_cluster(
                                                                    ui,
                                                                    mr.right_bottom(),
                                                                    &time_str,
                                                                    is_out,
                                                                    msg.ack,
                                                                    msg.is_starred,
                                                                    TEXT_MUTED,
                                                                    1.0,
                                                                );
                                                            }
                                                        });
                                                    })
                                                    .response
                                                    .interact(egui::Sense::click());
                                                // Aksesibilitas bubble: peran
                                                // label + pengirim, waktu, isi
                                                // ringkas untuk pembaca layar.
                                                {
                                                    let isi = if clean_caption.trim().is_empty() {
                                                        "media".to_string()
                                                    } else {
                                                        truncate_preview(&clean_caption, 120)
                                                    };
                                                    crate::ui::responsive::a11y(
                                                        &frame_resp,
                                                        egui::WidgetType::Label,
                                                        if is_out {
                                                            format!(
                                                                "Pesan Anda, {time_str}: {isi}"
                                                            )
                                                        } else {
                                                            format!(
                                                                "Pesan dari {sender_display}, {time_str}: {isi}"
                                                            )
                                                        },
                                                        None,
                                                    );
                                                }

                                                let bubble_rect = frame_resp.rect;

                                                // Ekor bubble segitiga di sudut luar
                                                // atas (pesan pertama rangkaian saja,
                                                // seperti WhatsApp).
                                                if !is_continuation {
                                                    let tail = if is_out {
                                                        vec![
                                                            egui::pos2(
                                                                bubble_rect.right() - 1.0,
                                                                bubble_rect.top(),
                                                            ),
                                                            egui::pos2(
                                                                bubble_rect.right() + 8.0,
                                                                bubble_rect.top(),
                                                            ),
                                                            egui::pos2(
                                                                bubble_rect.right() - 1.0,
                                                                bubble_rect.top() + 10.0,
                                                            ),
                                                        ]
                                                    } else {
                                                        vec![
                                                            egui::pos2(
                                                                bubble_rect.left() + 1.0,
                                                                bubble_rect.top(),
                                                            ),
                                                            egui::pos2(
                                                                bubble_rect.left() - 8.0,
                                                                bubble_rect.top(),
                                                            ),
                                                            egui::pos2(
                                                                bubble_rect.left() + 1.0,
                                                                bubble_rect.top() + 10.0,
                                                            ),
                                                        ]
                                                    };
                                                    ui.painter().add(
                                                        egui::Shape::convex_polygon(
                                                            tail,
                                                            fade(bubble_fill, entrance_t),
                                                            egui::Stroke::NONE,
                                                        ),
                                                    );
                                                }

                                                // Hover chevron (masuk 90/keluar 150 ms)
                                                // membuka menu pesan custom dari rect
                                                // chevron, seperti WhatsApp.
                                                if !self.selection_mode {
                                                    let chev_rect = egui::Rect::from_min_size(
                                                        egui::pos2(
                                                            bubble_rect.right() - 26.0,
                                                            bubble_rect.top() + 2.0,
                                                        ),
                                                        egui::vec2(24.0, 24.0),
                                                    );
                                                    let chev_resp = ui.interact(
                                                        chev_rect,
                                                        egui::Id::new((
                                                            "bubble_chev",
                                                            &chat_id,
                                                            &msg.message_id,
                                                        )),
                                                        egui::Sense::click(),
                                                    );
                                                    crate::ui::responsive::a11y(
                                                        &chev_resp,
                                                        egui::WidgetType::Button,
                                                        "Menu pesan".to_string(),
                                                        None,
                                                    );
                                                    crate::ui::responsive::focus_ring(
                                                        ui, &chev_resp, 12.0, 0.0,
                                                    );
                                                    let hover_t = anim_hover(
                                                        ctx,
                                                        egui::Id::new((
                                                            "bubble_hover",
                                                            &chat_id,
                                                            &msg.message_id,
                                                        )),
                                                        frame_resp.hovered()
                                                            || chev_resp.hovered(),
                                                    );
                                                    if hover_t > 0.01 {
                                                        ui.painter().circle_filled(
                                                            chev_rect.center(),
                                                            12.0,
                                                            fade(bubble_fill, 0.9 * hover_t),
                                                        );
                                                        paint_icon(
                                                            ui,
                                                            Icon::ChevronDown,
                                                            egui::Rect::from_center_size(
                                                                chev_rect.center(),
                                                                egui::vec2(16.0, 16.0),
                                                            ),
                                                            fade(TEXT_SECONDARY, hover_t),
                                                        );
                                                    }
                                                    if chev_resp
                                                        .on_hover_text("Menu pesan")
                                                        .clicked()
                                                    {
                                                        // Toggle: chevron yang sama
                                                        // menutup, chevron lain
                                                        // memindahkan menu.
                                                        match load_message_menu(ctx) {
                                                            Some(mut st)
                                                                if st.chat_id == chat_id
                                                                    && st.msg_id
                                                                        == msg.message_id
                                                                    && st.closing_since
                                                                        .is_none() =>
                                                            {
                                                                st.closing_since =
                                                                    Some(now_secs);
                                                                store_message_menu(
                                                                    ctx,
                                                                    Some(st),
                                                                );
                                                            }
                                                            _ => {
                                                                self.chat_options_open =
                                                                    false;
                                                                self.sidebar_menu_open =
                                                                    false;
                                                                self.profile_popover_open =
                                                                    false;
                                                                self.label_filter_open = false;
                                                                store_message_menu(
                                                                    ctx,
                                                                    Some(MessageMenuState {
                                                                        chat_id: chat_id
                                                                            .clone(),
                                                                        msg_id: msg
                                                                            .message_id
                                                                            .clone(),
                                                                        anchor: chev_rect,
                                                                        align_right: true,
                                                                        opened_at: now_secs,
                                                                        closing_since: None,
                                                                        menu_rect: None,
                                                                    }),
                                                                );
                                                            }
                                                        }
                                                    }
                                                    // Klik kanan pada bubble membuka
                                                    // menu yang sama dari titik klik
                                                    // (kecuali klik di dalam menu
                                                    // yang sedang terbuka).
                                                    let secondary = ctx.input(|i| {
                                                        i.pointer.button_clicked(
                                                            egui::PointerButton::Secondary,
                                                        )
                                                    });
                                                    if secondary {
                                                        if let Some(pos) = ctx
                                                            .input(|i| i.pointer.interact_pos())
                                                        {
                                                            let in_menu = load_message_menu(ctx)
                                                                .and_then(|st| st.menu_rect)
                                                                .is_some_and(|r| {
                                                                    r.contains(pos)
                                                                });
                                                            if bubble_rect.contains(pos)
                                                                && !in_menu
                                                            {
                                                                self.chat_options_open =
                                                                    false;
                                                                self.sidebar_menu_open =
                                                                    false;
                                                                self.profile_popover_open =
                                                                    false;
                                                                self.label_filter_open = false;
                                                                store_message_menu(
                                                                    ctx,
                                                                    Some(MessageMenuState {
                                                                        chat_id: chat_id
                                                                            .clone(),
                                                                        msg_id: msg
                                                                            .message_id
                                                                            .clone(),
                                                                        anchor: egui::Rect::from_min_size(
                                                                            pos,
                                                                            egui::Vec2::ZERO,
                                                                        ),
                                                                        align_right: false,
                                                                        opened_at: now_secs,
                                                                        closing_since: None,
                                                                        menu_rect: None,
                                                                    }),
                                                                );
                                                            }
                                                        }
                                                    }
                                                }

                                                // Reaksi overlay di tepi bawah bubble,
                                                // searah bubble (keluar=kanan,
                                                // masuk=kiri), tanpa menggeser layout.
                                                // Model hanya satu emoji (tanpa count).
                                                if let Some(ref react) = msg.reaction {
                                                    let (strip, _) = ui.allocate_exact_size(
                                                        egui::vec2(bubble_rect.width(), 12.0),
                                                        egui::Sense::hover(),
                                                    );
                                                    let _ = strip;
                                                    let pill_w = measure_text_width(
                                                        ctx,
                                                        react,
                                                        font_regular(12.0),
                                                    ) + 14.0;
                                                    let pill_x = if is_out {
                                                        bubble_rect.right() - 8.0 - pill_w
                                                    } else {
                                                        bubble_rect.left() + 8.0
                                                    };
                                                    let pill = egui::Rect::from_min_size(
                                                        egui::pos2(
                                                            pill_x,
                                                            bubble_rect.bottom() - 14.0,
                                                        ),
                                                        egui::vec2(pill_w, 20.0),
                                                    );
                                                    ui.painter()
                                                        .rect_filled(pill, 10.0, BG_ELEVATED);
                                                    ui.painter().rect_stroke(
                                                        pill,
                                                        10.0,
                                                        egui::Stroke::new(2.0_f32, BG_CHAT_CANVAS),
                                                        egui::StrokeKind::Outside,
                                                    );
                                                    paint_emoji_centered(ui, pill, react, 16.0);
                                                }

                                                // Menu konteks custom: baris reaksi + aksi
                                                // yang sama persis seperti sebelumnya, kini
                                                // Area Foreground dari titik asal dengan
                                                // masuk 150 ms (fade + skala semu
                                                // 0.94->1 + geser <=4 px dari anchor) dan
                                                // keluar 100 ms. Rect baris final sejak
                                                // frame pertama agar target klik stabil.
                                                if let Some(mut st) = load_message_menu(ctx) {
                                                    if st.chat_id == chat_id
                                                        && st.msg_id == msg.message_id
                                                    {
                                                        let closing = st.closing_since;
                                                        let alpha = match closing {
                                                            Some(since) => exit_alpha(
                                                                since,
                                                                now_secs,
                                                                if reduced_motion() {
                                                                    0.0
                                                                } else {
                                                                    DUR_MENU_EXIT
                                                                },
                                                            ),
                                                            None => {
                                                                entrance(ctx, st.opened_at, DUR_MENU)
                                                            }
                                                        };
                                                        if alpha <= 0.0 {
                                                            store_message_menu(ctx, None);
                                                        } else {
                                                            if closing.is_some() {
                                                                ctx.request_repaint();
                                                            }
                                                            let scale = 0.94 + 0.06 * alpha;
                                                            // Sasaran balas terstruktur:
                                                            // participant JID (bukan
                                                            // nama), tipe + caption asli.
                                                            let reply_rt = ReplyTarget::from_message(
                                                                msg,
                                                                &chat_id,
                                                                own_jid.as_deref(),
                                                                &sender_display,
                                                            );
                                                            let copyable: Option<String> =
                                                                if msg.is_revoked {
                                                                    None
                                                                } else if msg.msg_type == "text" {
                                                                    Some(msg.body.clone())
                                                                } else {
                                                                    reply_rt.as_ref().and_then(|r| {
                                                                        r.quoted_caption.clone()
                                                                    })
                                                                };
                                                            let dm_target = if is_multi_party && !is_out {
                                                                msg.sender_jid
                                                                    .as_deref()
                                                                    .and_then(canonical_user_jid)
                                                                    .filter(|j| {
                                                                        Some(j.as_str())
                                                                            != own_jid.as_deref()
                                                                    })
                                                            } else {
                                                                None
                                                            };
                                                            let is_media_msg = matches!(
                                                                msg.msg_type.as_str(),
                                                                "image"
                                                                    | "video"
                                                                    | "gif"
                                                                    | "document"
                                                                    | "audio"
                                                                    | "voice"
                                                                    | "sticker"
                                                            );
                                                            let now_unix =
                                                                chrono::Utc::now().timestamp();
                                                            let real_msg_id = !msg
                                                                .message_id
                                                                .starts_with("local-");
                                                            let can_edit_msg =
                                                                crate::message_ops::can_edit(
                                                                    msg, now_unix,
                                                                )
                                                                .is_ok();
                                                            let can_revoke_msg =
                                                                crate::message_ops::can_revoke(
                                                                    msg,
                                                                    chat_id.ends_with("@g.us"),
                                                                )
                                                                .is_ok();
                                                            let forwardable =
                                                                !msg.is_revoked && real_msg_id;
                                                            let pinned_active = msg
                                                                .pinned_until
                                                                .map(|t| t > now_unix)
                                                                .unwrap_or(false);
                                                            let row_count = (reply_rt.is_some() as u8
                                                                + dm_target.is_some() as u8
                                                                + forwardable as u8
                                                                + can_edit_msg as u8
                                                                + forwardable as u8
                                                                + 3
                                                                + copyable.is_some() as u8
                                                                + is_media_msg as u8
                                                                + real_msg_id as u8
                                                                + can_revoke_msg as u8)
                                                                as f32;
                                                            let menu_size = egui::vec2(
                                                                240.0,
                                                                8.0 + 34.0 + 9.0
                                                                    + row_count * 34.0
                                                                    + 8.0,
                                                            );
                                                            let (pos, _flip_x, flip_y) = menu_pos(
                                                                st.anchor,
                                                                menu_size,
                                                                ctx.screen_rect(),
                                                                st.align_right,
                                                            );
                                                            // Geser dari anchor: mulai 4 px
                                                            // lebih dekat titik asal.
                                                            let shift = egui::vec2(
                                                                (st.anchor.center().x
                                                                    - (pos.x + menu_size.x / 2.0))
                                                                    .signum()
                                                                    * 4.0
                                                                    * (1.0 - alpha),
                                                                if flip_y {
                                                                    4.0 * (1.0 - alpha)
                                                                } else {
                                                                    -4.0 * (1.0 - alpha)
                                                                },
                                                            );
                                                            let menu_rect = egui::Rect::from_min_size(
                                                                pos,
                                                                menu_size,
                                                            );
                                                            st.menu_rect = Some(menu_rect);
                                                            let mut close_now = false;
                                                            egui::Area::new(egui::Id::new(
                                                                "wahadesk_message_menu_area",
                                                            ))
                                                            .order(egui::Order::Foreground)
                                                            .fixed_pos(pos + shift)
                                                            .show(ctx, |ui| {
                                                                // Latar diskalakan semu
                                                                // (inset) menuju titik
                                                                // asal; isi di rect final.
                                                                let bg = egui::Rect::from_min_size(
                                                                    egui::pos2(0.0, 0.0),
                                                                    menu_size,
                                                                )
                                                                .shrink2(egui::vec2(
                                                                    (1.0 - scale)
                                                                        * menu_size.x
                                                                        / 2.0,
                                                                    (1.0 - scale)
                                                                        * menu_size.y
                                                                        / 2.0,
                                                                ));
                                                                let bg = bg.translate(ui.min_rect().min.to_vec2());
                                                                ui.painter().rect_filled(
                                                                    bg.translate(egui::vec2(0.0, 6.0)),
                                                                    12.0,
                                                                    egui::Color32::from_rgba_unmultiplied(
                                                                        0,
                                                                        0,
                                                                        0,
                                                                        (110.0 * alpha) as u8,
                                                                    ),
                                                                );
                                                                ui.painter().rect_filled(
                                                                    bg,
                                                                    12.0,
                                                                    fade(BG_POPOVER, alpha),
                                                                );
                                                                ui.painter().rect_stroke(
                                                                    bg,
                                                                    12.0,
                                                                    egui::Stroke::new(
                                                                        1.0_f32,
                                                                        fade(BORDER_SUBTLE, alpha),
                                                                    ),
                                                                    egui::StrokeKind::Inside,
                                                                );
                                                                egui::Frame::new()
                                                                    .inner_margin(
                                                                        egui::Margin::symmetric(8, 8),
                                                                    )
                                                                    .show(ui, |ui| {
                                                                        ui.set_width(224.0);
                                                                        ui.spacing_mut()
                                                                            .item_spacing =
                                                                            egui::Vec2::ZERO;
                                                                        if closing.is_some() {
                                                                            ui.disable();
                                                                        }
                                                                        ui.horizontal(|ui| {
                                                                            ui.spacing_mut()
                                                                                .item_spacing
                                                                                .x = 0.0;
                                                                            for emoji in [
                                                                                "👍", "❤️", "😂",
                                                                                "😮", "😢", "🙏",
                                                                            ] {
                                                                                let (er, eresp) = ui
                                                                                    .allocate_exact_size(
                                                                                        egui::vec2(
                                                                                            37.0, 34.0,
                                                                                        ),
                                                                                        egui::Sense::click(),
                                                                                    );
                                                                                if eresp.hovered() {
                                                                                    ui.painter()
                                                                                        .circle_filled(
                                                                                            er.center(),
                                                                                            16.0,
                                                                                            fade(
                                                                                                BG_HOVER_SUBTLE,
                                                                                                alpha,
                                                                                            ),
                                                                                        );
                                                                                    ui.ctx()
                                                                                        .set_cursor_icon(
                                                                                            egui::CursorIcon::PointingHand,
                                                                                        );
                                                                                }
paint_emoji_centered(ui, er, emoji, 24.0);
                                                                                if eresp
                                                                                    .on_hover_text(
                                                                                        "Beri reaksi",
                                                                                    )
                                                                                    .clicked()
                                                                                {
                                                                                    if let Some(
                                                                                        ref acc_id,
                                                                                    ) = active_acc
                                                                                    {
                                                                                        deferred_cmds.push(
                                                                                            AppCommand::ReactMessage {
                                                                                                account_id: acc_id.clone(),
                                                                                                chat_id: chat_id.clone(),
                                                                                                message_id: msg.message_id.clone(),
                                                                                                sender_jid: msg.sender_jid.clone(),
                                                                                                emoji: emoji.to_string(),
                                                                                            },
                                                                                        );
                                                                                    }
                                                                                    close_now = true;
                                                                                }
                                                                            }
                                                                        });
                                                                        ui.add_space(4.0);
                                                                        let (div, _) = ui
                                                                            .allocate_exact_size(
                                                                                egui::vec2(224.0, 1.0),
                                                                                egui::Sense::hover(),
                                                                            );
                                                                        ui.painter().rect_filled(
                                                                            div,
                                                                            0.0,
                                                                            fade(
                                                                                BORDER_SUBTLE,
                                                                                alpha,
                                                                            ),
                                                                        );
                                                                        ui.add_space(4.0);
                                                                        if let Some(rt) = reply_rt {
                                                                            if menu_row(ui, "Balas", alpha) {
                                                                                deferred_reply = Some(rt);
                                                                                close_now = true;
                                                                            }
                                                                        }
                                                                        if let Some(jid) = dm_target {
                                                                            if menu_row(ui, "Kirim pesan", alpha) {
                                                                                deferred_open_dm = Some((
                                                                                    jid,
                                                                                    sender_display.clone(),
                                                                                ));
                                                                                close_now = true;
                                                                            }
                                                                        }
                                                                        if forwardable
                                                                            && menu_row(ui, "Teruskan", alpha)
                                                                        {
                                                                            deferred_dialog = Some(
                                                                                MsgOpsDialog::Forward {
                                                                                    source_chat_id: chat_id.clone(),
                                                                                    message_id: msg.message_id.clone(),
                                                                                    search: String::new(),
                                                                                },
                                                                            );
                                                                            close_now = true;
                                                                        }
                                                                        if can_edit_msg
                                                                            && menu_row(ui, "Edit", alpha)
                                                                        {
                                                                            deferred_dialog = Some(
                                                                                MsgOpsDialog::Edit {
                                                                                    chat_id: chat_id.clone(),
                                                                                    message_id: msg.message_id.clone(),
                                                                                    text: msg.body.clone(),
                                                                                    error: None,
                                                                                },
                                                                            );
                                                                            close_now = true;
                                                                        }
                                                                        if forwardable
                                                                            && menu_row(
                                                                                ui,
                                                                                if pinned_active {
                                                                                    "Lepas semat"
                                                                                } else {
                                                                                    "Sematkan"
                                                                                },
                                                                                alpha,
                                                                            )
                                                                        {
                                                                            if pinned_active {
                                                                                if let Some(ref acc_id) = active_acc {
                                                                                    deferred_cmds.push(
                                                                                        AppCommand::PinMessage {
                                                                                            account_id: acc_id.clone(),
                                                                                            chat_id: chat_id.clone(),
                                                                                            message_id: msg.message_id.clone(),
                                                                                            duration_secs: None,
                                                                                        },
                                                                                    );
                                                                                }
                                                                            } else {
                                                                                deferred_dialog = Some(
                                                                                    MsgOpsDialog::Pin {
                                                                                        chat_id: chat_id.clone(),
                                                                                        message_id: msg.message_id.clone(),
                                                                                    },
                                                                                );
                                                                            }
                                                                            close_now = true;
                                                                        }
                                                                        if menu_row(
                                                                            ui,
                                                                            if msg.is_starred {
                                                                                "Lepas bintang"
                                                                            } else {
                                                                                "Bintangi"
                                                                            },
                                                                            alpha,
                                                                        ) {
                                                                            if let Some(ref acc_id) = active_acc {
                                                                                deferred_cmds.push(
                                                                                    AppCommand::StarMessage {
                                                                                        account_id: acc_id.clone(),
                                                                                        chat_id: chat_id.clone(),
                                                                                        message_id: msg.message_id.clone(),
                                                                                        starred: !msg.is_starred,
                                                                                    },
                                                                                );
                                                                                deferred_star = Some((
                                                                                    msg.message_id.clone(),
                                                                                    !msg.is_starred,
                                                                                ));
                                                                            }
                                                                            close_now = true;
                                                                        }
                                                                        if menu_row(ui, "Pilih pesan", alpha) {
                                                                            deferred_enter_select =
                                                                                Some(msg.message_id.clone());
                                                                            close_now = true;
                                                                        }
                                                                        if let Some(copy_text) = copyable {
                                                                            if menu_row(ui, "Salin", alpha) {
                                                                                ctx.copy_text(copy_text);
                                                                                deferred_banner = Some(
                                                                                    "Teks pesan disalin ke clipboard.".into(),
                                                                                );
                                                                                close_now = true;
                                                                            }
                                                                        }
                                                                        if is_media_msg
                                                                            && menu_row(
                                                                                ui,
                                                                                "Unduh / Buka Media",
                                                                                alpha,
                                                                            )
                                                                        {
                                                                            let fname = msg
                                                                                .file_name
                                                                                .as_deref()
                                                                                .unwrap_or(
                                                                                    msg.body
                                                                                        .as_str(),
                                                                                );
                                                                            if msg.msg_type
                                                                                == "document"
                                                                                && is_dangerous_executable_ext(fname)
                                                                            {
                                                                                deferred_danger_file =
                                                                                    Some(
                                                                                        fname
                                                                                            .to_string(),
                                                                                    );
                                                                            } else if let Some(
                                                                                ref acc_id,
                                                                            ) = active_acc
                                                                            {
                                                                                deferred_cmds.push(
                                                                                    AppCommand::FetchMedia {
                                                                                        account_id: acc_id.clone(),
                                                                                        message_id: msg.message_id.clone(),
                                                                                        open_after: true,
                                                                                        thumb_only: false,
                                                                                    },
                                                                                );
                                                                            }
                                                                            close_now = true;
                                                                        }
                                                                        if real_msg_id
                                                                            && menu_row(ui, "Hapus untuk saya", alpha)
                                                                        {
                                                                            deferred_dialog = Some(
                                                                                MsgOpsDialog::ConfirmDelete {
                                                                                    chat_id: chat_id.clone(),
                                                                                    message_ids: vec![msg.message_id.clone()],
                                                                                    for_everyone: false,
                                                                                },
                                                                            );
                                                                            close_now = true;
                                                                        }
                                                                        if can_revoke_msg
                                                                            && menu_row(ui, "Hapus untuk semua", alpha)
                                                                        {
                                                                            deferred_dialog = Some(
                                                                                MsgOpsDialog::ConfirmDelete {
                                                                                    chat_id: chat_id.clone(),
                                                                                    message_ids: vec![msg.message_id.clone()],
                                                                                    for_everyone: true,
                                                                                },
                                                                            );
                                                                            close_now = true;
                                                                        }
                                                                        if menu_row(
                                                                            ui,
                                                                            "Info pesan",
                                                                            alpha,
                                                                        ) {
                                                                            deferred_banner =
                                                                                Some(format!(
                                                                                    "Pengirim: {sender_display} | Tipe: {} | Waktu: {}",
                                                                                    msg.msg_type,
                                                                                    format_short_time_with_today(
                                                                                        msg.timestamp,
                                                                                        today
                                                                                    )
                                                                                ));
                                                                            close_now = true;
                                                                        }
                                                                    });
                                                            });
                                                            // Klik luar (bukan klik pembuka
                                                            // pada frame yang sama) menutup.
                                                            if closing.is_none()
                                                                && now_secs > st.opened_at
                                                                && ctx.input(|i| {
                                                                    i.pointer.any_click()
                                                                })
                                                                && !menu_rect.contains(
                                                                    ctx.input(|i| {
                                                                        i.pointer
                                                                            .interact_pos()
                                                                            .unwrap_or_default()
                                                                    }),
                                                                )
                                                            {
                                                                close_now = true;
                                                            }
                                                            if close_now && st.closing_since.is_none() {
                                                                st.closing_since = Some(now_secs);
                                                            }
                                                            store_message_menu(ctx, Some(st));
                                                        }
                                                    }
                                                }
                                            });
                                        });
                                    });
                                });

                            // F4-09: Scroll directly to quoted / searched message target
                            if self.scroll_to_message_id.as_deref() == Some(msg.message_id.as_str())
                            {
                                row_resp.response.scroll_to_me(Some(egui::Align::Center));
                                consume_scroll_target = true;
                            }
                        }

                        // F10-06: Inline call log rows belonging to this conversation
                        let chat_calls: Vec<_> = self
                            .calls_ui
                            .history
                            .iter()
                            .filter(|c| c.peer_jid == chat_id)
                            .take(3)
                            .cloned()
                            .collect();
                        for call_rec in &chat_calls {
                            ui.add_space(6.0);
                            crate::ui::calls::history::render_conversation_call_row(ui, call_rec);
                        }

                        ui.add_space(12.0);
                        if self.scroll_to_bottom_frames > 0 && self.scroll_to_message_id.is_none() {
                            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                            self.scroll_to_bottom_frames -= 1;
                        }
                    });
                // Lacak kedekatan ke bawah untuk auto-scroll pesan masuk.
                let dist_to_bottom = {
                    let max_offset =
                        (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
                    let dist = max_offset - scroll_out.state.offset.y;
                    self.conversation_near_bottom = dist <= 96.0;
                    if self.conversation_near_bottom {
                        self.pending_new_message_count = 0;
                    }
                    dist
                };
                // Paginasi riwayat: scroll ke atas saat semua pesan
                // termuat sudah dirender -> muat halaman lebih lama.
                // Jangkar posisi dijaga OlderMessagesLoaded.
                if win_start == 0
                    && self.messages_has_more
                    && !self.older_loading
                    && self.older_error.is_none()
                    && !self.messages.is_empty()
                    && scroll_out.state.offset.y < 240.0
                    && ctx.input(|i| i.smooth_scroll_delta.y > 1.0)
                {
                    if let (Some(acc_id), Some(first)) = (
                        self.selected_account_id.clone(),
                        self.messages.first().cloned(),
                    ) {
                        self.older_loading = true;
                        self.send_cmd(AppCommand::LoadOlderMessages {
                            account_id: acc_id,
                            chat_id: chat_id.clone(),
                            before_ts: first.timestamp,
                            before_id: first.message_id.clone(),
                            loaded_count: self.messages.len(),
                        });
                    }
                }
                // FAB scroll-to-bottom: fade + geser 140 ms, badge unread,
                // klik = scroll ke pesan terbaru (mekanisme scroll_to_cursor
                // + stick_to_bottom yang sudah ada).
                {
                    let fab_visible = dist_to_bottom > 240.0;
                    let fab_t = anim_bool(
                        ctx,
                        egui::Id::new(("wahadesk_scroll_fab", &chat_id)),
                        fab_visible,
                        0.14,
                    );
                    if fab_t > 0.01 {
                        let center = egui::pos2(
                            canvas_rect.right() - 44.0,
                            canvas_rect.bottom() - 36.0 + (1.0 - fab_t) * 8.0,
                        );
                        let fab_rect =
                            egui::Rect::from_center_size(center, egui::vec2(40.0, 40.0));
                        let fab_resp = ui.interact(
                            fab_rect,
                            egui::Id::new(("wahadesk_scroll_fab_btn", &chat_id)),
                            egui::Sense::click(),
                        );
                        ui.painter().circle_filled(
                            center + egui::vec2(0.0, 2.0),
                            20.0,
                            fade(egui::Color32::from_rgba_unmultiplied(0, 0, 0, 90), fab_t),
                        );
                        ui.painter()
                            .circle_filled(center, 20.0, fade(BG_ELEVATED, fab_t));
                        ui.painter().circle_stroke(
                            center,
                            20.0,
                            egui::Stroke::new(1.0_f32, fade(BORDER_SUBTLE, fab_t)),
                        );
                        paint_icon(
                            ui,
                            Icon::ChevronDown,
                            egui::Rect::from_center_size(center, egui::vec2(20.0, 20.0)),
                            fade(TEXT_BRIGHT, fab_t),
                        );
                        let badge_n = if self.pending_new_message_count > 0 {
                            self.pending_new_message_count
                        } else {
                            self.chat_initial_unread
                        };
                        if badge_n > 0 {
                            let badge_pos =
                                egui::pos2(fab_rect.right() - 4.0, fab_rect.top() + 4.0);
                            let badge_txt = if badge_n > 99 {
                                "99+".to_string()
                            } else {
                                badge_n.to_string()
                            };
                            let badge_w = if badge_txt.len() > 2 { 24.0 } else { 18.0 };
                            let badge_rect = egui::Rect::from_center_size(
                                badge_pos,
                                egui::vec2(badge_w, 18.0),
                            );
                            ui.painter()
                                .rect_filled(badge_rect, 9.0, fade(ACCENT_GREEN, fab_t));
                            ui.painter().text(
                                badge_pos,
                                egui::Align2::CENTER_CENTER,
                                badge_txt,
                                font_semibold(10.0),
                                fade(egui::Color32::from_rgb(0x0A, 0x0A, 0x0A), fab_t),
                            );
                        }
                        crate::ui::responsive::a11y(
                            &fab_resp,
                            egui::WidgetType::Button,
                            if badge_n > 0 {
                                format!("Ke pesan terbaru, {badge_n} pesan belum dibaca")
                            } else {
                                "Ke pesan terbaru".to_string()
                            },
                            None,
                        );
                        crate::ui::responsive::focus_ring(ui, &fab_resp, 20.0, 0.0);
                        if fab_resp.on_hover_text("Ke pesan terbaru").clicked() && fab_visible {
                            self.scroll_to_bottom_frames = 6;
                            self.conversation_near_bottom = true;
                            self.pending_new_message_count = 0;
                        }
                    }
                }
                if consume_scroll_target {
                    self.scroll_to_message_id = None;
                }
                for cmd in deferred_cmds {
                    self.send_cmd(cmd);
                }
                // Klik foto/video/GIF/stiker: buka viewer. Berkas penuh yang
                // sudah ter-cache dibuka seketika; selain itu unduh penuh
                // dulu (state mengunduh tampil di atas thumbnail).
                for message_id in deferred_media_open {
                    if matches!(self.runtime, crate::app_state::AppRuntime::Demo(_)) {
                        self.banner_info =
                            Some("Mode demo: media contoh tidak diunduh.".into());
                        continue;
                    }
                    if self.media_opening.contains(&message_id) {
                        continue;
                    }
                    if let Some(path) = self.media_full_paths.get(&message_id).cloned() {
                        if std::path::Path::new(&path).is_file() {
                            let (title, caption, kind, duration_s) = self
                                .messages
                                .iter()
                                .find(|m| m.message_id == message_id)
                                .map(|m| {
                                    (
                                        m.sender_name
                                            .clone()
                                            .unwrap_or_else(|| "Media Obrolan".into()),
                                        media_caption(&m.msg_type, &m.body),
                                        MediaKind::from_msg_type(
                                            &m.msg_type,
                                            &m.body,
                                            m.mime_type.as_deref(),
                                        ),
                                        m.duration_s,
                                    )
                                })
                                .unwrap_or_else(|| {
                                    (
                                        "Media Obrolan".into(),
                                        String::new(),
                                        MediaKind::Other,
                                        None,
                                    )
                                });
                            self.media_open_errors.remove(&message_id);
                            self.media_viewer.open_media_kind(
                                ctx,
                                std::path::PathBuf::from(path),
                                title,
                                caption,
                                kind,
                                duration_s,
                            );
                            continue;
                        }
                        // Cache hilang dari disk: unduh ulang di bawah.
                        self.media_full_paths.remove(&message_id);
                    }
                    if let Some(ref acc_id) = active_acc {
                        self.media_opening.insert(message_id.clone());
                        self.media_open_errors.remove(&message_id);
                        self.send_cmd(AppCommand::FetchMedia {
                            account_id: acc_id.clone(),
                            message_id,
                            open_after: true,
                            thumb_only: false,
                        });
                    }
                }
                for (message_id, thumb_only) in deferred_media_retry {
                    if matches!(self.runtime, crate::app_state::AppRuntime::Demo(_)) {
                        self.banner_info =
                            Some("Mode demo: media contoh tidak diunduh.".into());
                        continue;
                    }
                    if active_acc.is_some() && self.begin_media_preview(&message_id, true) {
                        if let Some(ref acc_id) = active_acc {
                            self.send_cmd(AppCommand::FetchMedia {
                                account_id: acc_id.clone(),
                                message_id,
                                open_after: false,
                                thumb_only,
                            });
                        }
                    }
                }
                if let Some(rt) = deferred_reply {
                    self.reply_target = Some(rt);
                    self.focus_composer = true;
                }
                if let Some((jid, name)) = deferred_open_dm {
                    self.open_or_start_dm(&jid, &name);
                }
                if let Some(dlg) = deferred_dialog {
                    open_msg_ops_dialog(ctx, dlg);
                }
                if msg_ops_dialog_open(ctx) {
                    let chats_snap = self.chats.clone();
                    let (dlg_cmd, dlg_err) =
                        render_msg_ops_dialog(ctx, active_acc.as_deref(), &chats_snap);
                    if let Some(cmd) = dlg_cmd {
                        self.send_cmd(cmd);
                    }
                    if let Some(e) = dlg_err {
                        self.banner_error = Some(e);
                    }
                }
                if let Some(bi) = deferred_banner {
                    self.banner_info = Some(bi);
                }
                if let Some(df) = deferred_danger_file {
                    self.dangerous_file_warning = Some(df);
                }
                if let Some(qid) = deferred_jump_id {
                    self.scroll_to_message_id = Some(qid.clone());
                    self.highlighted_message_id = Some((qid, now_secs));
                }
                if let Some(mid) = deferred_enter_select {
                    self.selection_mode = true;
                    self.selected_message_ids.insert(mid);
                }
                if let Some((mid, starred)) = deferred_star {
                    if let Some(m) = self.messages.iter_mut().find(|m| m.message_id == mid) {
                        m.is_starred = starred;
                    }
                }

                // Sticker Drawer (issue 5): Terbaru / Favorit / Paket /
                // Semua, honest counts, failed placeholders, lazy render.
                // WhatsApp has no API to list every pack installed on
                // the phone; only known packs show.
                if sticker_t > 0.01 {
                    ui.add_space((1.0 - sticker_t) * 10.0);
                    egui::Frame::new()
                        .fill(BG_SIDEBAR)
                        .inner_margin(egui::Margin::symmetric(14, 8))
                        .show(ui, |ui| {
                            ui.set_opacity(sticker_t);
                            ui.set_width(ui.available_width());
                            ui.set_height(264.0 * sticker_t);
                            ui.horizontal(|ui| {
                                ui.label(rich_semibold(
                                    format!(
                                        "Stiker Tersinkron ({})",
                                        self.sticker_counts.total.max(self.stickers.len())
                                    ),
                                    13.0,
                                    TEXT_PRIMARY,
                                ));
                                if self.sticker_loading {
                                    ui.spinner();
                                }
                                if ui.small_button("Segarkan Stiker").clicked() {
                                    if let Some(ref acc_id) = active_acc {
                                        self.sticker_loading = true;
                                        self.sticker_status = Some(
                                            "Memulai sinkronisasi stiker di latar…".into(),
                                        );
                                        self.send_cmd(AppCommand::LoadStickers {
                                            account_id: acc_id.clone(),
                                            refresh: true,
                                            retry_failed: true,
                                        });
                                    }
                                }
                                if !chat_read_only
                                    && ui.small_button("+ Impor Stiker (.webp/.png)").clicked()
                                {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .add_filter("Sticker", &["webp", "png"])
                                        .pick_file()
                                    {
                                        if let Some(ref acc_id) = active_acc {
                                            self.send_cmd(AppCommand::SendMediaFile {
                                                account_id: acc_id.clone(),
                                                chat_id: chat_id.clone(),
                                                path,
                                                kind_override: Some("sticker".into()),
                                                caption: String::new(),
                                            });
                                            self.show_sticker_drawer = false;
                                        }
                                    }
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("Tutup").clicked() {
                                            self.show_sticker_drawer = false;
                                        }
                                    },
                                );
                            });
                            ui.horizontal(|ui| {
                                let tabs = [
                                    (
                                        crate::app_state::StickerTab::Recent,
                                        format!("Terbaru ({})", self.sticker_counts.recent),
                                    ),
                                    (
                                        crate::app_state::StickerTab::Favorite,
                                        format!("Favorit ({})", self.sticker_counts.favorite),
                                    ),
                                    (
                                        crate::app_state::StickerTab::Packs,
                                        format!("Paket ({})", self.sticker_counts.packs),
                                    ),
                                    (
                                        crate::app_state::StickerTab::All,
                                        format!("Semua ({})", self.sticker_counts.total),
                                    ),
                                ];
                                for (tab, label) in tabs {
                                    if ui
                                        .selectable_label(self.sticker_tab == tab, label)
                                        .clicked()
                                        && self.sticker_tab != tab
                                    {
                                        self.sticker_tab = tab;
                                        self.sticker_visible = 96;
                                    }
                                }
                                if self.sticker_counts.failed + self.sticker_counts.pending > 0 {
                                    ui.label(rich_regular(
                                        format!(
                                            "{} belum terunduh",
                                            self.sticker_counts.failed
                                                + self.sticker_counts.pending
                                        ),
                                        11.5,
                                        TEXT_MUTED,
                                    ));
                                }
                            });
                            if let Some(status) = self.sticker_status.clone() {
                                ui.label(rich_regular(status, 11.5, TEXT_MUTED));
                            }
                            ui.add_space(4.0);
                            let mut clicked_sticker: Option<(String, String)> = None;
                            let mut show_more = false;
                            egui::ScrollArea::vertical().show(ui, |ui| {
                                match self.sticker_tab {
                                    crate::app_state::StickerTab::Packs => {
                                        ui.label(rich_regular(
                                            "Hanya paket yang pernah terungkap ke perangkat ini (mis. diterima di chat) yang dapat ditampilkan; WhatsApp tidak menyediakan daftar semua paket terpasang di HP.",
                                            11.5,
                                            TEXT_MUTED,
                                        ));
                                        if self.sticker_packs.is_empty() {
                                            ui.label(rich_regular(
                                                "Belum ada paket stiker yang diketahui. Paket muncul setelah diterima/dikirim di chat, lalu isi lengkapnya diunduh otomatis.",
                                                12.5,
                                                TEXT_MUTED,
                                            ));
                                        }
                                        for pack in self.sticker_packs.clone() {
                                            let title = if pack.name.is_empty() {
                                                "Paket tanpa nama".to_string()
                                            } else {
                                                pack.name.clone()
                                            };
                                            ui.label(rich_semibold(
                                                format!(
                                                    "{} — {} stiker ({} siap{})",
                                                    title,
                                                    pack.sticker_count,
                                                    pack.ready_count,
                                                    if pack.failed_count > 0 {
                                                        format!(", {} gagal", pack.failed_count)
                                                    } else {
                                                        String::new()
                                                    }
                                                ),
                                                12.5,
                                                TEXT_PRIMARY,
                                            ));
                                            if !pack.publisher.is_empty() {
                                                ui.label(rich_regular(
                                                    pack.publisher.clone(),
                                                    11.0,
                                                    TEXT_MUTED,
                                                ));
                                            }
                                            if pack.state == "failed" || pack.state == "partial" {
                                                ui.label(rich_regular(
                                                    format!(
                                                        "Status paket: {}{}",
                                                        pack.state,
                                                        pack.error
                                                            .as_deref()
                                                            .map(|e| format!(" — {e}"))
                                                            .unwrap_or_default()
                                                    ),
                                                    11.0,
                                                    TEXT_MUTED,
                                                ));
                                            }
                                            let entries: Vec<&crate::app_state::StickerEntry> =
                                                pack.sticker_sha256s
                                                    .iter()
                                                    .filter_map(|sha| {
                                                        self.stickers
                                                            .iter()
                                                            .find(|e| &e.meta.sha256 == sha)
                                                    })
                                                    .collect();
                                            if let Some(clicked) = sticker_entry_grid(
                                                ui,
                                                &entries,
                                                self.sticker_visible,
                                                chat_read_only,
                                            ) {
                                                clicked_sticker = Some(clicked);
                                            }
                                            if entries.len() > self.sticker_visible
                                                && ui
                                                    .small_button(format!(
                                                        "Tampilkan lebih banyak ({} dari {})",
                                                        self.sticker_visible,
                                                        entries.len()
                                                    ))
                                                    .clicked()
                                            {
                                                show_more = true;
                                            }
                                            ui.add_space(6.0);
                                        }
                                    }
                                    tab => {
                                        let entries: Vec<&crate::app_state::StickerEntry> = self
                                            .stickers
                                            .iter()
                                            .filter(|e| match tab {
                                                crate::app_state::StickerTab::Recent => {
                                                    e.meta.is_recent
                                                }
                                                crate::app_state::StickerTab::Favorite => {
                                                    e.meta.is_favorite
                                                }
                                                _ => true,
                                            })
                                            .collect();
                                        if entries.is_empty() {
                                            let empty = match tab {
                                                crate::app_state::StickerTab::Recent => {
                                                    "Belum ada stiker terbaru tersinkron dari HP."
                                                }
                                                crate::app_state::StickerTab::Favorite => {
                                                    "Belum ada stiker favorit tersinkron dari HP."
                                                }
                                                _ => {
                                                    "Belum ada stiker tersinkron. Klik Segarkan Stiker atau kirim/terima stiker di WhatsApp."
                                                }
                                            };
                                            ui.label(rich_regular(empty, 12.5, TEXT_MUTED));
                                        } else {
                                            if let Some(clicked) = sticker_entry_grid(
                                                ui,
                                                &entries,
                                                self.sticker_visible,
                                                chat_read_only,
                                            ) {
                                                clicked_sticker = Some(clicked);
                                            }
                                            if entries.len() > self.sticker_visible
                                                && ui
                                                    .small_button(format!(
                                                        "Tampilkan lebih banyak ({} dari {})",
                                                        self.sticker_visible,
                                                        entries.len()
                                                    ))
                                                    .clicked()
                                            {
                                                show_more = true;
                                            }
                                        }
                                    }
                                }
                            });
                            if show_more {
                                self.sticker_visible += 96;
                            }
                            if let Some((sha256, mimetype)) = clicked_sticker {
                                if let Some(ref acc_id) = active_acc {
                                    self.send_cmd(AppCommand::SendStickerByHash {
                                        account_id: acc_id.clone(),
                                        chat_id: chat_id.clone(),
                                        sha256,
                                        mimetype,
                                    });
                                    self.show_sticker_drawer = false;
                                }
                            }
                        });
                }

                // F4-13: Selection Action Bar (replaces composer while selecting messages)
                if self.selection_mode {
                    let count = self.selected_message_ids.len();
                    egui::Frame::new()
                        .fill(BG_SURFACE)
                        .inner_margin(egui::Margin::symmetric(18, 14))
                        .show(ui, |ui| {
                            ui.set_opacity(selection_t.max(0.01));
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(rich_semibold(
                                    format!("{count} pesan dipilih"),
                                    14.0,
                                    TEXT_BRIGHT,
                                ));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("Batal").clicked() {
                                            self.selection_mode = false;
                                            self.selected_message_ids.clear();
                                        }
                                        if ui
                                            .add_enabled(
                                                count > 0,
                                                egui::Button::new("Hapus untuk saya"),
                                            )
                                            .on_hover_text(
                                                "Hapus untuk Anda; sinkron perangkat lain tidak terjamin seketika",
                                            )
                                            .clicked()
                                        {
                                            let del: Vec<String> = self
                                                .selected_message_ids
                                                .iter()
                                                .cloned()
                                                .collect();
                                            if let Some(ref acc_id) = active_acc {
                                                self.send_cmd(
                                                    AppCommand::DeleteMessagesForMe {
                                                        account_id: acc_id.clone(),
                                                        chat_id: chat_id.clone(),
                                                        message_ids: del,
                                                    },
                                                );
                                            }
                                            self.selection_mode = false;
                                            self.selected_message_ids.clear();
                                        }
                                        if ui
                                            .add_enabled(
                                                count > 0,
                                                egui::Button::new("Sembunyikan di sini"),
                                            )
                                            .on_hover_text(
                                                "Sembunyikan hanya di komputer ini; pesan tetap ada di WhatsApp",
                                            )
                                            .clicked()
                                        {
                                            let del: Vec<String> = self
                                                .selected_message_ids
                                                .iter()
                                                .cloned()
                                                .collect();
                                            if let Some(ref acc_id) = active_acc {
                                                self.send_cmd(
                                                    AppCommand::HideMessagesLocal {
                                                        account_id: acc_id.clone(),
                                                        chat_id: chat_id.clone(),
                                                        message_ids: del,
                                                    },
                                                );
                                            }
                                            self.selection_mode = false;
                                            self.selected_message_ids.clear();
                                        }
                                        // Hapus untuk semua: hanya pesan
                                        // sendiri (DELETE resmi WAHA).
                                        let all_own = count > 0
                                            && self
                                                .messages
                                                .iter()
                                                .filter(|m| {
                                                    self.selected_message_ids
                                                        .contains(&m.message_id)
                                                })
                                                .all(|m| {
                                                    m.direction
                                                        == MessageDirection::Outbound
                                                });
                                        if ui
                                            .add_enabled(
                                                all_own,
                                                egui::Button::new("Hapus untuk semua"),
                                            )
                                            .on_hover_text(if all_own {
                                                "Hapus pesan sendiri untuk semua orang"
                                            } else {
                                                "Hanya pesan sendiri yang bisa dihapus untuk semua"
                                            })
                                            .clicked()
                                        {
                                            let del: Vec<String> = self
                                                .selected_message_ids
                                                .iter()
                                                .cloned()
                                                .collect();
                                            if let Some(ref acc_id) = active_acc {
                                                self.send_cmd(
                                                    AppCommand::DeleteMessagesForEveryone {
                                                        account_id: acc_id.clone(),
                                                        chat_id: chat_id.clone(),
                                                        message_ids: del,
                                                    },
                                                );
                                            }
                                            self.selection_mode = false;
                                            self.selected_message_ids.clear();
                                        }
                                        if ui
                                            .add_enabled(
                                                count > 0,
                                                egui::Button::new("Salin ke kolom ketik"),
                                            )
                                            .clicked()
                                        {
                                            let joined: String = self
                                                .messages
                                                .iter()
                                                .filter(|m| {
                                                    self.selected_message_ids
                                                        .contains(&m.message_id)
                                                })
                                                .map(|m| m.body.as_str())
                                                .collect::<Vec<_>>()
                                                .join("\n");
                                            self.composer_text = joined;
                                            self.selection_mode = false;
                                            self.selected_message_ids.clear();
                                            self.banner_info = Some(
                                                "Pesan terpilih disalin ke kolom ketik (belum diteruskan)."
                                                    .into(),
                                            );
                                        }
                                        if ui
                                            .add_enabled(count > 0, egui::Button::new("Salin"))
                                            .clicked()
                                        {
                                            let joined: String = self
                                                .messages
                                                .iter()
                                                .filter(|m| {
                                                    self.selected_message_ids
                                                        .contains(&m.message_id)
                                                })
                                                .map(|m| {
                                                    format!(
                                                        "{}: {}",
                                                        m.sender_name
                                                            .as_deref()
                                                            .unwrap_or("Kontak"),
                                                        m.body
                                                    )
                                                })
                                                .collect::<Vec<_>>()
                                                .join("\n");
                                            ctx.copy_text(joined);
                                            self.selection_mode = false;
                                            self.selected_message_ids.clear();
                                            self.banner_info = Some(format!(
                                                "{count} pesan disalin ke clipboard."
                                            ));
                                        }
                                    },
                                );
                            });
                        });
                    return;
                }

                // F4-16 & F4-17: Floating Pill Composer Bar
                let is_read_only = chat_read_only;
                let is_recording = self.voice_recorder.is_recording();
                let rec_elapsed = if is_recording {
                    self.vn_record_started
                        .map(|t0| (now_secs - t0).max(0.0) as u32)
                        .unwrap_or(0)
                } else {
                    0
                };
                let reply_snap = self.reply_target.clone();
                let sending_this_chat = self.is_sending_in_chat(&chat_id);
                let composer_action = render_composer_bar(
                    ui,
                    &mut self.composer_text,
                    reply_snap.as_ref(),
                    &mut self.focus_composer,
                    sending_this_chat,
                    self.ambiguous_send_warning,
                    is_read_only,
                    is_recording,
                    rec_elapsed,
                    &mut self.show_attach_menu,
                    &mut self.show_emoji_picker,
                    self.show_sticker_drawer,
                    self.feature_flags.assistant,
                    &mut self.focus_composer_pending,
                );

                // F4-17: Keep per-chat draft synchronized live
                if self.composer_text.trim().is_empty() {
                    self.drafts.remove(&chat_id);
                } else {
                    self.drafts.insert(chat_id.clone(), self.composer_text.clone());
                }

                // Indikator mengetik nyata: startTyping di-throttle
                // (maks 1x/4 dtk per chat), stopTyping saat kolom kosong
                // atau pindah chat. Tanpa capability typing, tidak kirim.
                if self.engine_capabilities.typing && !is_read_only {
                    if let Some(ref acc_id) = active_acc {
                        let has_text = !self.composer_text.trim().is_empty();
                        match self.typing_sent.clone() {
                            Some((sent_chat, _sent_at)) if sent_chat != chat_id => {
                                self.send_cmd(AppCommand::SetTyping {
                                    account_id: acc_id.clone(),
                                    chat_id: sent_chat,
                                    typing: false,
                                });
                                self.typing_sent = None;
                            }
                            Some((_, sent_at)) if !has_text => {
                                let _ = sent_at;
                                self.send_cmd(AppCommand::SetTyping {
                                    account_id: acc_id.clone(),
                                    chat_id: chat_id.clone(),
                                    typing: false,
                                });
                                self.typing_sent = None;
                            }
                            Some((_, sent_at)) if now_secs - sent_at < 4.0 => {}
                            _ if has_text => {
                                self.send_cmd(AppCommand::SetTyping {
                                    account_id: acc_id.clone(),
                                    chat_id: chat_id.clone(),
                                    typing: true,
                                });
                                self.typing_sent = Some((chat_id.clone(), now_secs));
                            }
                            _ => {}
                        }
                    }
                }

                // Caption media = teks composer saat melampirkan; teks
                // dikonsumsi sebagai caption (bukan dibuang diam-diam),
                // dan kegagalan kirim menampilkan caption di banner galat.
                let take_caption = |app: &mut Self| -> String {
                    let caption = app.composer_text.trim().to_string();
                    if !caption.is_empty() {
                        app.composer_text.clear();
                        app.drafts.remove(&chat_id);
                    }
                    caption
                };
                match composer_action {
                    ComposerAction::SendText => self.trigger_send(),
                    ComposerAction::AttachMedia => {
                        if !is_read_only {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter(
                                    "Foto & Video",
                                    &["png", "jpg", "jpeg", "webp", "mp4"],
                                )
                                .pick_file()
                            {
                                if let Some(ref acc_id) = active_acc {
                                    let caption = take_caption(self);
                                    self.send_cmd(AppCommand::SendMediaFile {
                                        account_id: acc_id.clone(),
                                        chat_id: chat_id.clone(),
                                        path,
                                        kind_override: None,
                                        caption,
                                    });
                                }
                            }
                        }
                    }
                    ComposerAction::AttachDocument => {
                        if !is_read_only {
                            if let Some(path) = rfd::FileDialog::new().pick_file() {
                                if let Some(ref acc_id) = active_acc {
                                    let caption = take_caption(self);
                                    self.send_cmd(AppCommand::SendMediaFile {
                                        account_id: acc_id.clone(),
                                        chat_id: chat_id.clone(),
                                        path,
                                        kind_override: Some("document".into()),
                                        caption,
                                    });
                                }
                            }
                        }
                    }
                    ComposerAction::AttachAudio => {
                        if !is_read_only {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("Audio", &["mp3", "ogg", "wav", "m4a", "opus"])
                                .pick_file()
                            {
                                if let Some(ref acc_id) = active_acc {
                                    let caption = take_caption(self);
                                    self.send_cmd(AppCommand::SendMediaFile {
                                        account_id: acc_id.clone(),
                                        chat_id: chat_id.clone(),
                                        path,
                                        kind_override: Some("audio".into()),
                                        caption,
                                    });
                                }
                            }
                        }
                    }
                    ComposerAction::AttachGif => {
                        if !is_read_only {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("GIF dari MP4", &["mp4", "gif"])
                                .pick_file()
                            {
                                let is_gif = path
                                    .extension()
                                    .and_then(|s| s.to_str())
                                    .map(|e| e.eq_ignore_ascii_case("gif"))
                                    .unwrap_or(false);
                                if is_gif {
                                    self.banner_error = Some(
                                        "Berkas .gif mentah belum bisa dikirim sebagai GIF (konversi belum tersedia). Pilih berkas MP4.".into(),
                                    );
                                } else if let Some(ref acc_id) = active_acc {
                                    let caption = take_caption(self);
                                    self.send_cmd(AppCommand::SendMediaFile {
                                        account_id: acc_id.clone(),
                                        chat_id: chat_id.clone(),
                                        path,
                                        kind_override: Some("gif".into()),
                                        caption,
                                    });
                                }
                            }
                        }
                    }
                    ComposerAction::AttachPoll => {
                        if !is_read_only {
                            open_msg_ops_dialog(
                                ctx,
                                MsgOpsDialog::Poll {
                                    chat_id: chat_id.clone(),
                                    name: String::new(),
                                    options: vec![String::new(), String::new()],
                                    multiple: false,
                                    error: None,
                                },
                            );
                        }
                    }
                    ComposerAction::AttachLocation => {
                        if !is_read_only {
                            open_msg_ops_dialog(
                                ctx,
                                MsgOpsDialog::Location {
                                    chat_id: chat_id.clone(),
                                    lat: String::new(),
                                    lng: String::new(),
                                    name: String::new(),
                                    address: String::new(),
                                    error: None,
                                },
                            );
                        }
                    }
                    ComposerAction::AttachContact => {
                        if !is_read_only {
                            open_msg_ops_dialog(
                                ctx,
                                MsgOpsDialog::Contact {
                                    chat_id: chat_id.clone(),
                                    name: String::new(),
                                    phone: String::new(),
                                    error: None,
                                },
                            );
                        }
                    }
                    ComposerAction::ToggleStickerDrawer => {
                        if is_read_only {
                            self.show_sticker_drawer = false;
                        } else {
                            self.show_sticker_drawer = !self.show_sticker_drawer;
                        }
                        if self.show_sticker_drawer {
                            if let Some(ref acc_id) = active_acc {
                                self.sticker_loading = true;
                                self.send_cmd(AppCommand::LoadStickers {
                                    account_id: acc_id.clone(),
                                    refresh: false,
                                    retry_failed: true,
                                });
                            }
                        }
                    }
                    ComposerAction::ToggleEmojiPicker => {}
                    ComposerAction::InsertEmoji(em) => {
                        if !is_read_only {
                            self.composer_text.push_str(&em);
                        }
                    }
                    ComposerAction::StartVoiceRecord => {
                        if is_read_only {
                            self.banner_info = Some(
                                "Obrolan ini baca-saja; pesan suara tidak dapat dikirim.".into(),
                            );
                        } else {
                        let temp_dir = self.data_dir.join("tmp_vn");
                        match self.voice_recorder.start(&temp_dir) {
                            Ok(()) => {
                                self.vn_record_started = Some(now_secs);
                            }
                            Err(e) => self.banner_error = Some(e),
                        }
                        }
                    }
                    ComposerAction::StopAndSendVoice => {
                        self.vn_record_started = None;
                        if is_read_only {
                            self.voice_recorder.cancel();
                            self.banner_info = Some(
                                "Obrolan ini baca-saja; pesan suara tidak dikirim.".into(),
                            );
                        } else {
                        match self.voice_recorder.stop_and_encode() {
                            Ok(vn) => {
                                if let Some(ref acc_id) = active_acc {
                                    self.send_cmd(AppCommand::SendVoiceBytes {
                                        account_id: acc_id.clone(),
                                        chat_id: chat_id.clone(),
                                        filename: vn.filename,
                                        bytes: vn.bytes,
                                        duration_s: vn.duration_s,
                                        waveform: vn.waveform,
                                    });
                                }
                            }
                            Err(e) => self.banner_error = Some(e),
                        }
                        }
                    }
                    ComposerAction::CancelVoiceRecord => {
                        self.vn_record_started = None;
                        self.voice_recorder.cancel();
                    }
                    ComposerAction::ClearReply => {
                        self.reply_target = None;
                    }
                    ComposerAction::OpenWritingHelp => {
                        self.assistant_ui.writing_help_result = None;
                        self.assistant_ui.writing_help_open = true;
                    }
                    ComposerAction::None => {}
                }
            });
    }
}

/// Renders up to `visible` sticker entries (lazy rendering). Ready
/// stickers are image buttons; pending/failed are honest placeholders.
/// Returns (sha256, mimetype) of the clicked ready sticker.
fn sticker_entry_grid(
    ui: &mut egui::Ui,
    entries: &[&crate::app_state::StickerEntry],
    visible: usize,
    chat_read_only: bool,
) -> Option<(String, String)> {
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        for entry in entries.iter().take(visible) {
            ui.vertical(|ui| {
                ui.set_width(76.0);
                match &entry.texture {
                    Some(tex) => {
                        let btn = egui::ImageButton::new(
                            egui::Image::new(tex).fit_to_exact_size(egui::vec2(72.0, 72.0)),
                        );
                        let resp = ui.add_enabled(!chat_read_only, btn);
                        let resp = if entry.meta.is_lottie {
                            resp.on_hover_text("Stiker Lottie (pratinjau frame)")
                        } else if entry.meta.is_animated {
                            resp.on_hover_text("Stiker animasi (pratinjau frame pertama)")
                        } else {
                            resp
                        };
                        if resp.clicked() {
                            clicked =
                                Some((entry.meta.sha256.clone(), entry.meta.mimetype.clone()));
                        }
                    }
                    None => {
                        let label = if entry.meta.state == "failed" {
                            "Gagal"
                        } else {
                            "Menunggu"
                        };
                        let resp = ui.add_enabled(
                            false,
                            egui::Button::new(label).min_size(egui::vec2(72.0, 72.0)),
                        );
                        if let Some(err) = &entry.meta.error {
                            resp.on_hover_text(err.clone());
                        }
                    }
                }
                if entry.meta.is_lottie {
                    ui.label(rich_regular("Lottie", 10.0, TEXT_MUTED));
                } else if entry.meta.is_animated {
                    ui.label(rich_regular("Animasi", 10.0, TEXT_MUTED));
                }
            });
        }
    });
    clicked
}
