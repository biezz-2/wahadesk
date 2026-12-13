use crate::theme::*;
use crate::ui::anim::{anim_hover, fade, popover_alpha, DUR_POPOVER, DUR_POPOVER_EXIT};
use crate::ui::icons::{paint_icon, Icon};
use crate::ui::{popover_outside_click_closes, popover_y};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use wahadesk_core::ChatLabel;

/// F6-07: Complete real action set for Menu Opsi Chat (ZERO dummy `Notify` variants!).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatMenuAction {
    None,
    /// Buka chat sasaran dan fokus composer ("Kirim pesan").
    SendMessage,
    OpenGroupInfo,
    OpenSearch,
    OpenMediaHub,
    EnterSelectMessages,
    MuteFor(Option<i64>),
    ToggleLockChat,
    OpenChangePin,
    CycleChatTheme,
    ToggleFavorite,
    ToggleArchive,
    TogglePinned,
    ToggleChatLabel(String),
    AskAssistantAboutChat,
    CloseChat,
    RequestClearChat,
    RequestLeaveGroup,
}

#[derive(Default)]
pub struct ChatMenuSubmenuState {
    pub mute_open: bool,
    pub labels_open: bool,
}

#[derive(Default)]
pub struct CreateLabelDialogState {
    pub open: bool,
    pub name: String,
    pub color_idx: usize,
}

pub const LABEL_COLOR_PALETTE: &[&str] = &[
    "#53A6FD", "#FFD279", "#21C063", "#00A884", "#FC9775", "#A791FF", "#53BDEB", "#FF72A1",
];

/// Progres popover 0->1 masuk (`DUR_POPOVER` ease-out) dan 1->0 keluar
/// (`DUR_POPOVER_EXIT` ease-in) lewat fase di data sementara egui
/// (`popover_alpha`). Mengembalikan `None` bila tidak perlu dirender.
/// Skala semu 0.96->1.0 mengikuti alpha; baris menu tetap di rect
/// finalnya (lihat `menu_row`: tinggi tidak diskalakan lagi) agar
/// target klik tidak bergeser selama animasi.
fn popover_entrance(ctx: &egui::Context, id: &'static str, open: bool) -> Option<(f32, f32)> {
    popover_alpha(ctx, id, open, DUR_POPOVER, DUR_POPOVER_EXIT)
        .map(|alpha| (alpha, 0.96 + 0.04 * alpha))
}

pub fn parse_hex_color(hex: &str) -> egui::Color32 {
    // Jangan slice &str per byte: input multibyte (mis. "Ã©Ã©Ã©" = 6 byte)
    // akan panic di batas karakter. Validasi byte ASCII hex dulu.
    let s = hex.trim().trim_start_matches('#');
    let b = s.as_bytes();
    if b.len() == 6 && b.iter().all(|c| c.is_ascii_hexdigit()) {
        // Aman: seluruhnya ASCII, jadi batas byte = batas karakter.
        if let (Ok(r), Ok(g), Ok(bl)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        ) {
            return egui::Color32::from_rgb(r, g, bl);
        }
    }
    ACCENT_GREEN
}

/// F6-07 (Screen 12): Popover â€” Menu Opsi Chat (248px, #232626, divider #363939)
/// Every menu item is wired to a real persistent action â€” no dummy Notify items!
#[allow(clippy::too_many_arguments)]
pub fn render_chat_options_popover(
    ctx: &egui::Context,
    open: &mut bool,
    sub: &mut ChatMenuSubmenuState,
    anchor: egui::Pos2,
    opened_at: f64,
    is_group: bool,
    is_channel: bool,
    is_favorite: bool,
    is_archived: bool,
    is_pinned: bool,
    is_muted: bool,
    is_locked: bool,
    assistant_enabled: bool,
    labels: &[ChatLabel],
    assigned_label_names: Option<&HashSet<String>>,
    pin_mute_local_only: bool,
) -> ChatMenuAction {
    // Fase keluar: tetap render fade-out 100 ms setelah `open` false,
    // tetapi aksi klik diabaikan (lihat pengembalian di akhir).
    let Some((alpha, scale)) = popover_entrance(ctx, "wahadesk_chat_options_entrance", *open)
    else {
        sub.mute_open = false;
        sub.labels_open = false;
        return ChatMenuAction::None;
    };
    let closing = !*open;

    let mut action = ChatMenuAction::None;
    let mut close_menu = false;
    let pop_w = 248.0 * scale;
    // Estimasi tinggi untuk flip/clamp vertikal agar menu dari baris bawah
    // daftar tidak meluber keluar layar.
    let est_rows = 14.0
        + if is_locked { 1.0 } else { 0.0 }
        + if assistant_enabled { 1.0 } else { 0.0 }
        + if is_group { 1.0 } else { 0.0 }
        + if sub.mute_open { 3.0 } else { 0.0 }
        + if sub.labels_open {
            labels.len() as f32
        } else {
            0.0
        };
    let est_h = est_rows * 38.0 + 24.0;
    let pop_y = popover_y(anchor.y, est_h, ctx.screen_rect().height()) - (1.0 - alpha) * 4.0;

    egui::Area::new(egui::Id::new("figcraft_chat_options_popover"))
        .order(egui::Order::Foreground)
        // Tepi kanan menempel di anchor; popover "tumbuh" dari titik asal.
        .fixed_pos(egui::pos2((anchor.x - pop_w).max(80.0), pop_y))
        .show(ctx, |ui| {
            let resp = egui::Frame::new()
                .fill(fade(BG_POPOVER, alpha))
                .corner_radius(egui::CornerRadius::same(12))
                .stroke(egui::Stroke::new(1.0_f32, fade(BORDER_SUBTLE, alpha)))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: egui::Color32::from_rgba_unmultiplied(0, 0, 0, (150.0 * alpha) as u8),
                })
                .inner_margin(egui::Margin::symmetric(0, 8))
                .show(ui, |ui| {
                    ui.set_width(pop_w);

                    // Aksi utama klik kanan chat: kirim pesan ke chat ini.
                    if menu_row(
                        ui,
                        Icon::Chat,
                        if is_channel {
                            "Buka saluran"
                        } else {
                            "Kirim pesan"
                        },
                        TEXT_PRIMARY,
                        false,
                        alpha,
                        scale,
                    ) {
                        action = ChatMenuAction::SendMessage;
                        close_menu = true;
                    }
                    let info_label = if is_group {
                        "Info grup"
                    } else if is_channel {
                        "Info saluran"
                    } else {
                        "Info kontak"
                    };
                    if menu_row(
                        ui,
                        Icon::Info,
                        info_label,
                        TEXT_PRIMARY,
                        false,
                        alpha,
                        scale,
                    ) {
                        action = ChatMenuAction::OpenGroupInfo;
                        close_menu = true;
                    }
                    if menu_row(
                        ui,
                        Icon::Search,
                        "Cari pesan",
                        TEXT_PRIMARY,
                        false,
                        alpha,
                        scale,
                    ) {
                        action = ChatMenuAction::OpenSearch;
                        close_menu = true;
                    }
                    if menu_row(
                        ui,
                        Icon::Media,
                        "Media, dokumen & tautan",
                        TEXT_PRIMARY,
                        false,
                        alpha,
                        scale,
                    ) {
                        action = ChatMenuAction::OpenMediaHub;
                        close_menu = true;
                    }
                    if menu_row(
                        ui,
                        Icon::SelectCheck,
                        "Pilih pesan",
                        TEXT_PRIMARY,
                        false,
                        alpha,
                        scale,
                    ) {
                        action = ChatMenuAction::EnterSelectMessages;
                        close_menu = true;
                    }
                    // Senyapkan â€º inline submenu (8 jam / 1 minggu / Selalu / Bunyikan)
                    if menu_row(
                        ui,
                        Icon::Mute,
                        if pin_mute_local_only {
                            if is_muted {
                                "Notifikasi disenyapkan (lokal)"
                            } else {
                                "Senyapkan notifikasi (lokal)"
                            }
                        } else if is_muted {
                            "Notifikasi disenyapkan"
                        } else {
                            "Senyapkan notifikasi"
                        },
                        TEXT_PRIMARY,
                        true,
                        alpha,
                        scale,
                    ) {
                        sub.mute_open = !sub.mute_open;
                        sub.labels_open = false;
                    }
                    if sub.mute_open {
                        egui::Frame::new()
                            .fill(fade(BG_ELEVATED, alpha))
                            .inner_margin(egui::Margin::symmetric(0, 4))
                            .show(ui, |ui| {
                                let now = chrono::Utc::now().timestamp();
                                if submenu_row(ui, "8 jam", None, alpha) {
                                    action = ChatMenuAction::MuteFor(Some(now + 8 * 3600));
                                    close_menu = true;
                                }
                                if submenu_row(ui, "1 minggu", None, alpha) {
                                    action = ChatMenuAction::MuteFor(Some(now + 7 * 86_400));
                                    close_menu = true;
                                }
                                if submenu_row(ui, "Selalu", None, alpha) {
                                    action = ChatMenuAction::MuteFor(Some(-1));
                                    close_menu = true;
                                }
                                if is_muted && submenu_row(ui, "Bunyikan", None, alpha) {
                                    action = ChatMenuAction::MuteFor(None);
                                    close_menu = true;
                                }
                            });
                    }

                    // Kunci chat + Ubah PIN
                    let lock_lbl = if is_locked {
                        "Buka kunci chat"
                    } else {
                        "Kunci chat"
                    };
                    if menu_row(ui, Icon::Lock, lock_lbl, TEXT_PRIMARY, false, alpha, scale) {
                        action = ChatMenuAction::ToggleLockChat;
                        close_menu = true;
                    }
                    if is_locked
                        && menu_row(
                            ui,
                            Icon::Lock,
                            "Ubah PIN kunci",
                            TEXT_SECONDARY,
                            false,
                            alpha,
                            scale,
                        )
                    {
                        action = ChatMenuAction::OpenChangePin;
                        close_menu = true;
                    }
                    if menu_row(
                        ui,
                        Icon::Theme,
                        "Tema obrolan",
                        TEXT_PRIMARY,
                        false,
                        alpha,
                        scale,
                    ) {
                        action = ChatMenuAction::CycleChatTheme;
                        close_menu = true;
                    }
                    let fav_label = if is_favorite {
                        "Hapus dari favorit"
                    } else {
                        "Tambah ke favorit"
                    };
                    if menu_row(ui, Icon::Star, fav_label, TEXT_PRIMARY, false, alpha, scale) {
                        action = ChatMenuAction::ToggleFavorite;
                        close_menu = true;
                    }
                    if menu_row(
                        ui,
                        Icon::Archive,
                        if is_archived {
                            "Batalkan arsip"
                        } else {
                            "Arsipkan"
                        },
                        TEXT_PRIMARY,
                        false,
                        alpha,
                        scale,
                    ) {
                        action = ChatMenuAction::ToggleArchive;
                        close_menu = true;
                    }
                    if menu_row(
                        ui,
                        Icon::Pin,
                        if pin_mute_local_only {
                            if is_pinned {
                                "Lepas sematan (lokal)"
                            } else {
                                "Sematkan (lokal)"
                            }
                        } else if is_pinned {
                            "Lepas sematan"
                        } else {
                            "Sematkan"
                        },
                        TEXT_PRIMARY,
                        false,
                        alpha,
                        scale,
                    ) {
                        action = ChatMenuAction::TogglePinned;
                        close_menu = true;
                    }

                    // Tambah ke daftar â€º inline label assignment submenu
                    // Tanpa label, baris ini item mati: sembunyikan.
                    if !labels.is_empty()
                        && menu_row(
                            ui,
                            Icon::Tag,
                            "Tambah ke daftar",
                            TEXT_PRIMARY,
                            true,
                            alpha,
                            scale,
                        )
                    {
                        sub.labels_open = !sub.labels_open;
                        sub.mute_open = false;
                    }
                    if sub.labels_open {
                        egui::Frame::new()
                            .fill(fade(BG_ELEVATED, alpha))
                            .inner_margin(egui::Margin::symmetric(0, 4))
                            .show(ui, |ui| {
                                for lbl in labels {
                                    let assigned = assigned_label_names
                                        .map(|s| s.contains(&lbl.name))
                                        .unwrap_or(false);
                                    // Titik warna label + centang ikon bila terpasang
                                    // (menggantikan prefiks teks "[x]"/"[ ]").
                                    let dot = parse_hex_color(&lbl.color_hex);
                                    if submenu_row(ui, &lbl.name, Some((dot, assigned)), alpha) {
                                        action = ChatMenuAction::ToggleChatLabel(lbl.id.clone());
                                        close_menu = true;
                                    }
                                }
                            });
                    }

                    // F9-U02 & D6: Only shown when assistant feature is ON
                    if assistant_enabled
                        && menu_row(
                            ui,
                            Icon::Sparkle,
                            "Tanya asisten tentang chat ini",
                            ACCENT_BLUE,
                            false,
                            alpha,
                            scale,
                        )
                    {
                        action = ChatMenuAction::AskAssistantAboutChat;
                        close_menu = true;
                    }

                    // Divider (#363939)
                    ui.add_space(4.0);
                    let (div, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 1.0),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(div, 0.0, fade(BORDER_MENU, alpha));
                    ui.add_space(4.0);

                    if menu_row(
                        ui,
                        Icon::Close,
                        "Tutup obrolan",
                        TEXT_PRIMARY,
                        false,
                        alpha,
                        scale,
                    ) {
                        action = ChatMenuAction::CloseChat;
                        close_menu = true;
                    }
                    if menu_row(
                        ui,
                        Icon::Broom,
                        "Bersihkan obrolan",
                        TEXT_PRIMARY,
                        false,
                        alpha,
                        scale,
                    ) {
                        action = ChatMenuAction::RequestClearChat;
                        close_menu = true;
                    }
                    // Hanya grup sungguhan (@g.us); saluran @newsletter
                    // tidak punya aksi keluar grup.
                    if is_group
                        && !is_channel
                        && menu_row(
                            ui,
                            Icon::Logout,
                            "Keluar dari grup",
                            ACCENT_DANGER,
                            false,
                            alpha,
                            scale,
                        )
                    {
                        action = ChatMenuAction::RequestLeaveGroup;
                        close_menu = true;
                    }
                });

            if close_menu
                || ui.input(|i| i.key_pressed(egui::Key::Escape))
                || popover_outside_click_closes(
                    opened_at,
                    ui.input(|i| i.time),
                    ui.input(|i| i.pointer.any_click()),
                    resp.response
                        .rect
                        .contains(ui.input(|i| i.pointer.interact_pos().unwrap_or_default())),
                )
            {
                *open = false;
                sub.mute_open = false;
                sub.labels_open = false;
            }
        });

    if closing {
        ChatMenuAction::None
    } else {
        action
    }
}

pub enum LabelDropdownAction {
    None,
    SelectLabel(Option<String>),
    OpenCreateLabel,
}

/// F6-08 (Screen 13): Dropdown â€” Filter Daftar & Label (224px, #232626)
/// Shows live per-label chat counts and opens the persistent "+ Daftar baru" modal.
pub fn render_label_filter_dropdown(
    ctx: &egui::Context,
    open: &mut bool,
    anchor: egui::Pos2,
    opened_at: f64,
    selected_label: Option<&str>,
    labels: &[ChatLabel],
    chat_labels: &HashMap<String, HashSet<String>>,
) -> LabelDropdownAction {
    let Some((alpha, scale)) = popover_entrance(ctx, "wahadesk_label_dropdown_entrance", *open)
    else {
        return LabelDropdownAction::None;
    };
    let closing = !*open;

    let mut action = LabelDropdownAction::None;
    let mut close_menu = false;
    let pop_w = 224.0 * scale;
    let est_h = (labels.len() as f32 + 2.0) * 38.0 + 24.0;
    let pop_y = popover_y(anchor.y, est_h, ctx.screen_rect().height()) - (1.0 - alpha) * 4.0;

    egui::Area::new(egui::Id::new("figcraft_label_filter_dropdown"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(anchor.x.max(72.0), pop_y))
        .show(ctx, |ui| {
            let resp = egui::Frame::new()
                .fill(fade(BG_POPOVER, alpha))
                .corner_radius(egui::CornerRadius::same(12))
                .stroke(egui::Stroke::new(1.0_f32, fade(BORDER_SUBTLE, alpha)))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: egui::Color32::from_rgba_unmultiplied(0, 0, 0, (150.0 * alpha) as u8),
                })
                .inner_margin(egui::Margin::symmetric(0, 8))
                .show(ui, |ui| {
                    ui.set_width(pop_w);

                    if selected_label.is_some()
                        && menu_row(
                            ui,
                            Icon::Refresh,
                            "Semua daftar (Reset)",
                            ACCENT_GREEN,
                            false,
                            alpha,
                            scale,
                        )
                    {
                        action = LabelDropdownAction::SelectLabel(None);
                        close_menu = true;
                    }

                    for lbl in labels {
                        let is_sel = selected_label == Some(lbl.name.as_str());
                        let count = chat_labels
                            .values()
                            .filter(|set| set.contains(&lbl.name))
                            .count();
                        let dot_color = parse_hex_color(&lbl.color_hex);

                        let (r, row_resp) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 38.0),
                            egui::Sense::click(),
                        );
                        let hover_t = anim_hover(
                            ui.ctx(),
                            row_resp.id.with("wahadesk_label_row_hover"),
                            row_resp.hovered(),
                        );
                        if is_sel {
                            ui.painter()
                                .rect_filled(r, 0.0, fade(ACTIVE_PILL_BG, alpha));
                        } else if hover_t > 0.01 {
                            ui.painter().rect_filled(
                                r,
                                0.0,
                                fade(BG_HOVER_SUBTLE, hover_t * alpha),
                            );
                        }
                        ui.painter().circle_filled(
                            egui::pos2(r.left() + 20.0, r.center().y),
                            5.0,
                            fade(dot_color, alpha),
                        );
                        ui.painter().text(
                            egui::pos2(r.left() + 34.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            &lbl.name,
                            font_regular(13.0),
                            fade(
                                if is_sel {
                                    ACTIVE_PILL_TEXT
                                } else {
                                    TEXT_PRIMARY
                                },
                                alpha,
                            ),
                        );
                        if count > 0 {
                            ui.painter().text(
                                egui::pos2(r.right() - 16.0, r.center().y),
                                egui::Align2::RIGHT_CENTER,
                                count.to_string(),
                                font_medium(11.5),
                                fade(TEXT_SECONDARY, alpha),
                            );
                        }
                        if row_resp.clicked() {
                            action = LabelDropdownAction::SelectLabel(Some(lbl.name.clone()));
                            close_menu = true;
                        }
                    }

                    ui.add_space(4.0);
                    let (div, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 1.0),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(div, 0.0, fade(BORDER_MENU, alpha));
                    ui.add_space(4.0);

                    if menu_row(
                        ui,
                        Icon::Plus,
                        "Daftar baru",
                        BRAND_WA_GREEN,
                        false,
                        alpha,
                        scale,
                    ) {
                        action = LabelDropdownAction::OpenCreateLabel;
                        close_menu = true;
                    }
                });

            if close_menu
                || ui.input(|i| i.key_pressed(egui::Key::Escape))
                || popover_outside_click_closes(
                    opened_at,
                    ui.input(|i| i.time),
                    ui.input(|i| i.pointer.any_click()),
                    resp.response
                        .rect
                        .contains(ui.input(|i| i.pointer.interact_pos().unwrap_or_default())),
                )
            {
                *open = false;
            }
        });

    if closing {
        LabelDropdownAction::None
    } else {
        action
    }
}

/// F6-08: Persistent "+ Daftar baru" modal (name + 8 colors).
pub fn render_create_label_dialog(
    ctx: &egui::Context,
    state: &mut CreateLabelDialogState,
) -> Option<(String, String)> {
    if !state.open {
        return None;
    }
    let mut created = None;
    egui::Window::new("Buat Daftar / Label Baru")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_max_width(340.0);
            ui.label(rich_medium("Nama daftar", 12.5, TEXT_PRIMARY));
            ui.add(
                egui::TextEdit::singleline(&mut state.name)
                    .hint_text("Contoh: Prioritas VIP")
                    .desired_width(310.0),
            );
            ui.add_space(10.0);
            ui.label(rich_medium("Pilih warna", 12.5, TEXT_PRIMARY));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for (i, hex) in LABEL_COLOR_PALETTE.iter().enumerate() {
                    let c = parse_hex_color(hex);
                    let (r, resp) =
                        ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
                    ui.painter().circle_filled(r.center(), 10.0, c);
                    if state.color_idx == i {
                        ui.painter().circle_stroke(
                            r.center(),
                            12.5,
                            egui::Stroke::new(2.0_f32, TEXT_BRIGHT),
                        );
                    }
                    if resp.clicked() {
                        state.color_idx = i;
                    }
                }
            });
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if ui.button("Batal").clicked() {
                    state.open = false;
                    state.name.clear();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can_save = !state.name.trim().is_empty();
                    let btn = egui::Button::new(rich_semibold(
                        "Buat Daftar",
                        13.0,
                        egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                    ))
                    .fill(BRAND_WA_GREEN)
                    .corner_radius(egui::CornerRadius::same(16));
                    if ui.add_enabled(can_save, btn).clicked() {
                        let color = LABEL_COLOR_PALETTE
                            [state.color_idx % LABEL_COLOR_PALETTE.len()]
                        .to_string();
                        created = Some((state.name.trim().to_string(), color));
                        state.name.clear();
                        state.open = false;
                    }
                });
            });
        });
    created
}

/// Baris menu popover gaya WhatsApp layar 12: tinggi 38 (diskalakan saat
/// entrance), ikon monokrom `ICON_MUTED` konsisten untuk semua aksi â€”
/// hanya aksi destruktif yang ikon+teksnya merah â€” hover memudar
/// `DUR_HOVER`, dan seluruh baris ikut alpha entrance popover.
#[allow(clippy::too_many_arguments)]
fn menu_row(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    text_color: egui::Color32,
    has_submenu: bool,
    alpha: f32,
    _scale: f32,
) -> bool {
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 38.0), egui::Sense::click());
    let hover_t = anim_hover(
        ui.ctx(),
        resp.id.with("wahadesk_menu_row_hover"),
        resp.hovered(),
    );
    if hover_t > 0.01 {
        ui.painter()
            .rect_filled(r, 0.0, fade(BG_HOVER_SUBTLE, hover_t * alpha));
    }
    let icon_color = if text_color == ACCENT_DANGER {
        ACCENT_DANGER
    } else {
        ICON_MUTED
    };
    paint_icon(
        ui,
        icon,
        egui::Rect::from_center_size(
            egui::pos2(r.left() + 22.0, r.center().y),
            egui::vec2(16.0, 16.0),
        ),
        fade(icon_color, alpha),
    );
    ui.painter().text(
        egui::pos2(r.left() + 44.0, r.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font_regular(13.5),
        fade(text_color, alpha),
    );
    if has_submenu {
        paint_icon(
            ui,
            Icon::ChevronRight,
            egui::Rect::from_center_size(
                egui::pos2(r.right() - 16.0, r.center().y),
                egui::vec2(12.0, 12.0),
            ),
            fade(ICON_MUTED, alpha),
        );
    }
    resp.clicked()
}

/// Baris submenu inline (senyapkan / tambah ke daftar): teks sejajar label
/// menu utama (indent 44), hover memudar, opsional titik warna label di
/// kiri dan centang hijau di kanan bila label sudah terpasang.
fn submenu_row(
    ui: &mut egui::Ui,
    label: &str,
    label_dot: Option<(egui::Color32, bool)>,
    alpha: f32,
) -> bool {
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 34.0), egui::Sense::click());
    let hover_t = anim_hover(
        ui.ctx(),
        resp.id.with("wahadesk_submenu_row_hover"),
        resp.hovered(),
    );
    if hover_t > 0.01 {
        ui.painter()
            .rect_filled(r, 0.0, fade(BG_HOVER_SUBTLE, hover_t * alpha));
    }
    if let Some((dot, assigned)) = label_dot {
        ui.painter().circle_filled(
            egui::pos2(r.left() + 22.0, r.center().y),
            5.0,
            fade(dot, alpha),
        );
        if assigned {
            paint_icon(
                ui,
                Icon::Check,
                egui::Rect::from_center_size(
                    egui::pos2(r.right() - 18.0, r.center().y),
                    egui::vec2(14.0, 14.0),
                ),
                fade(ACCENT_GREEN, alpha),
            );
        }
    }
    ui.painter().text(
        egui::pos2(r.left() + 44.0, r.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font_regular(13.0),
        fade(TEXT_PRIMARY, alpha),
    );
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::parse_hex_color;
    use crate::theme::ACCENT_GREEN;
    use eframe::egui;

    #[test]
    fn parse_hex_color_valid_and_invalid() {
        assert_eq!(
            parse_hex_color("#53A6FD"),
            egui::Color32::from_rgb(0x53, 0xA6, 0xFD)
        );
        assert_eq!(
            parse_hex_color("21c063"),
            egui::Color32::from_rgb(0x21, 0xC0, 0x63)
        );
        assert_eq!(parse_hex_color("#XYZXYZ"), ACCENT_GREEN);
        assert_eq!(parse_hex_color(""), ACCENT_GREEN);
        assert_eq!(parse_hex_color("#12345"), ACCENT_GREEN);
    }

    #[test]
    fn parse_hex_color_multibyte_does_not_panic() {
        // 3 karakter x 2 byte = 6 byte: slicing lama panic di batas karakter.
        assert_eq!(parse_hex_color("Ã©Ã©Ã©"), ACCENT_GREEN);
        assert_eq!(parse_hex_color("#Ã©Ã©Ã©"), ACCENT_GREEN);
        assert_eq!(parse_hex_color("ðŸŽ‰ðŸŽ‰"), ACCENT_GREEN);
    }
}
