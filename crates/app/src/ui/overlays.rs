use crate::theme::*;
use crate::ui::DEFAULT_LABELS;
use eframe::egui;

pub enum ChatMenuAction {
    None,
    OpenGroupInfo,
    OpenSearch,
    ToggleFavorite,
    OpenMediaHub,
    CloseChat,
    Notify(String),
}

/// Screen 12: Popover — Menu Opsi Chat (248x436, bg #232626, divider #363939)
pub fn render_chat_options_popover(
    ctx: &egui::Context,
    open: &mut bool,
    anchor: egui::Pos2,
    is_group: bool,
    is_favorite: bool,
) -> ChatMenuAction {
    if !*open {
        return ChatMenuAction::None;
    }

    let mut action = ChatMenuAction::None;
    let mut clicked_inside = false;

    egui::Area::new(egui::Id::new("figcraft_chat_options_popover"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2((anchor.x - 248.0).max(80.0), anchor.y + 6.0))
        .show(ctx, |ui| {
            let resp = egui::Frame::new()
                .fill(BG_POPOVER)
                .corner_radius(egui::CornerRadius::same(12))
                .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: egui::Color32::from_rgba_unmultiplied(0, 0, 0, 150),
                })
                .inner_margin(egui::Margin::symmetric(0, 8))
                .show(ui, |ui| {
                    ui.set_width(248.0);

                    let info_label = if is_group { "Info grup" } else { "Info kontak" };
                    if menu_row(ui, "ℹ", info_label, TEXT_PRIMARY) {
                        action = ChatMenuAction::OpenGroupInfo;
                        clicked_inside = true;
                    }
                    if menu_row(ui, "🔍", "Cari pesan", TEXT_PRIMARY) {
                        action = ChatMenuAction::OpenSearch;
                        clicked_inside = true;
                    }
                    if menu_row(ui, "🖼", "Media, dokumen & tautan", TEXT_PRIMARY) {
                        action = ChatMenuAction::OpenMediaHub;
                        clicked_inside = true;
                    }
                    if menu_row(ui, "☑", "Pilih pesan", TEXT_PRIMARY) {
                        action = ChatMenuAction::Notify("Mode pilih pesan aktif".into());
                        clicked_inside = true;
                    }
                    if menu_row(ui, "🔕", "Senyapkan notifikasi", TEXT_PRIMARY) {
                        action = ChatMenuAction::Notify("Notifikasi obrolan disenyapkan".into());
                        clicked_inside = true;
                    }
                    if menu_row(ui, "🔒", "Kunci chat", TEXT_PRIMARY) {
                        action = ChatMenuAction::Notify("Chat dikunci secara lokal".into());
                        clicked_inside = true;
                    }
                    if menu_row(ui, "🎨", "Tema obrolan", TEXT_PRIMARY) {
                        action =
                            ChatMenuAction::Notify("Tema obrolan: Dark Mode (FigCraft)".into());
                        clicked_inside = true;
                    }
                    let fav_label = if is_favorite {
                        "Hapus dari favorit"
                    } else {
                        "Tambah ke favorit"
                    };
                    if menu_row(ui, "★", fav_label, TEXT_PRIMARY) {
                        action = ChatMenuAction::ToggleFavorite;
                        clicked_inside = true;
                    }
                    if menu_row(ui, "🏷", "Tambah ke daftar", TEXT_PRIMARY) {
                        action = ChatMenuAction::Notify("Pilih label dari filter daftar".into());
                        clicked_inside = true;
                    }

                    // Menu Divider (#363939)
                    ui.add_space(4.0);
                    let (div, _) =
                        ui.allocate_exact_size(egui::vec2(248.0, 1.0), egui::Sense::hover());
                    ui.painter().rect_filled(div, 0.0, BORDER_MENU);
                    ui.add_space(4.0);

                    if menu_row(ui, "✕", "Tutup obrolan", TEXT_PRIMARY) {
                        action = ChatMenuAction::CloseChat;
                        clicked_inside = true;
                    }
                    if menu_row(ui, "🧹", "Bersihkan obrolan", TEXT_PRIMARY) {
                        action = ChatMenuAction::Notify(
                            "Gunakan Setelan → Privasi untuk hapus cache".into(),
                        );
                        clicked_inside = true;
                    }
                    if is_group
                        && menu_row(
                            ui,
                            "🚪",
                            "Keluar dari grup",
                            egui::Color32::from_rgb(0xF1, 0x5C, 0x6D),
                        )
                    {
                        action = ChatMenuAction::Notify(
                            "Keluar dari grup memerlukan konfirmasi di perangkat".into(),
                        );
                        clicked_inside = true;
                    }
                });

            if clicked_inside
                || ui.input(|i| i.key_pressed(egui::Key::Escape))
                || (ui.input(|i| i.pointer.any_click())
                    && !resp
                        .response
                        .rect
                        .contains(ui.input(|i| i.pointer.interact_pos().unwrap_or_default())))
            {
                *open = false;
            }
        });

    action
}

/// Screen 13: Dropdown — Filter Daftar & Label (224x324, bg #232626, divider #363939)
pub fn render_label_filter_dropdown(
    ctx: &egui::Context,
    open: &mut bool,
    anchor: egui::Pos2,
    selected_label: &mut Option<String>,
) -> Option<String> {
    if !*open {
        return None;
    }

    let mut notice = None;
    let mut clicked_inside = false;

    egui::Area::new(egui::Id::new("figcraft_label_filter_dropdown"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(anchor.x.max(72.0), anchor.y + 4.0))
        .show(ctx, |ui| {
            let resp = egui::Frame::new()
                .fill(BG_POPOVER)
                .corner_radius(egui::CornerRadius::same(12))
                .stroke(egui::Stroke::new(1.0_f32, BORDER_SUBTLE))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: egui::Color32::from_rgba_unmultiplied(0, 0, 0, 150),
                })
                .inner_margin(egui::Margin::symmetric(0, 8))
                .show(ui, |ui| {
                    ui.set_width(224.0);

                    if selected_label.is_some()
                        && menu_row(ui, "↺", "Semua daftar (Reset)", ACCENT_GREEN)
                    {
                        *selected_label = None;
                        clicked_inside = true;
                    }

                    for (label, dot_color) in DEFAULT_LABELS {
                        let is_sel = selected_label.as_deref() == Some(*label);
                        let (r, row_resp) =
                            ui.allocate_exact_size(egui::vec2(224.0, 38.0), egui::Sense::click());
                        if is_sel {
                            ui.painter().rect_filled(r, 0.0, ACTIVE_PILL_BG);
                        } else if row_resp.hovered() {
                            ui.painter().rect_filled(
                                r,
                                0.0,
                                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 12),
                            );
                        }
                        ui.painter().circle_filled(
                            egui::pos2(r.left() + 22.0, r.center().y),
                            5.0,
                            *dot_color,
                        );
                        ui.painter().text(
                            egui::pos2(r.left() + 38.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            *label,
                            egui::FontId::proportional(13.5),
                            if is_sel {
                                ACTIVE_PILL_TEXT
                            } else {
                                TEXT_PRIMARY
                            },
                        );
                        if row_resp.clicked() {
                            *selected_label = Some((*label).to_string());
                            clicked_inside = true;
                        }
                    }

                    // Divider (#363939)
                    ui.add_space(4.0);
                    let (div, _) =
                        ui.allocate_exact_size(egui::vec2(224.0, 1.0), egui::Sense::hover());
                    ui.painter().rect_filled(div, 0.0, BORDER_MENU);
                    ui.add_space(4.0);

                    if menu_row(ui, "+", "Daftar baru", ACCENT_GREEN) {
                        notice = Some("Fitur tambah daftar kustom siap digunakan".to_string());
                        clicked_inside = true;
                    }
                });

            if clicked_inside
                || ui.input(|i| i.key_pressed(egui::Key::Escape))
                || (ui.input(|i| i.pointer.any_click())
                    && !resp
                        .response
                        .rect
                        .contains(ui.input(|i| i.pointer.interact_pos().unwrap_or_default())))
            {
                *open = false;
            }
        });

    notice
}

fn menu_row(ui: &mut egui::Ui, icon: &str, label: &str, text_color: egui::Color32) -> bool {
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 38.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            r,
            0.0,
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 14),
        );
    }
    ui.painter().text(
        egui::pos2(r.left() + 20.0, r.center().y),
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(14.0),
        text_color,
    );
    ui.painter().text(
        egui::pos2(r.left() + 40.0, r.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.5),
        text_color,
    );
    resp.clicked()
}
