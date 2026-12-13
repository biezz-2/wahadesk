//! Dialog operasi pesan: edit, hapus (untuk saya/semua), semat,
//! teruskan asli, polling, lokasi, kontak. State di data sementara
//! egui (pola menu konteks pesan) agar struct aplikasi tidak berubah.
//! Semua form divalidasi dengan `crate::message_ops`; kegagalan tampil
//! di dialog/banner, tidak pernah senyap.

use eframe::egui;

use crate::worker::AppCommand;

#[derive(Clone)]
pub enum MsgOpsDialog {
    Edit {
        chat_id: String,
        message_id: String,
        text: String,
        error: Option<String>,
    },
    ConfirmDelete {
        chat_id: String,
        message_ids: Vec<String>,
        for_everyone: bool,
    },
    Pin {
        chat_id: String,
        message_id: String,
    },
    Forward {
        source_chat_id: String,
        message_id: String,
        search: String,
    },
    Poll {
        chat_id: String,
        name: String,
        options: Vec<String>,
        multiple: bool,
        error: Option<String>,
    },
    Location {
        chat_id: String,
        lat: String,
        lng: String,
        name: String,
        address: String,
        error: Option<String>,
    },
    Contact {
        chat_id: String,
        name: String,
        phone: String,
        error: Option<String>,
    },
}

fn dialog_id() -> egui::Id {
    egui::Id::new("wahadesk_msg_ops_dialog")
}

pub fn msg_ops_dialog_open(ctx: &egui::Context) -> bool {
    load_dialog(ctx).is_some()
}

pub fn open_msg_ops_dialog(ctx: &egui::Context, dialog: MsgOpsDialog) {
    ctx.data_mut(|d| d.insert_temp(dialog_id(), dialog));
}

fn load_dialog(ctx: &egui::Context) -> Option<MsgOpsDialog> {
    ctx.data_mut(|d| d.get_temp::<MsgOpsDialog>(dialog_id()))
}

fn store_dialog(ctx: &egui::Context, dialog: Option<MsgOpsDialog>) {
    ctx.data_mut(|d| match dialog {
        Some(dlg) => {
            d.insert_temp(dialog_id(), dlg);
        }
        None => {
            d.remove::<MsgOpsDialog>(dialog_id());
        }
    });
}

fn title_of(dialog: &MsgOpsDialog) -> &'static str {
    match dialog {
        MsgOpsDialog::Edit { .. } => "Edit pesan",
        MsgOpsDialog::ConfirmDelete { for_everyone, .. } => {
            if *for_everyone {
                "Hapus untuk semua?"
            } else {
                "Hapus untuk saya?"
            }
        }
        MsgOpsDialog::Pin { .. } => "Sematkan pesan",
        MsgOpsDialog::Forward { .. } => "Teruskan pesan ke…",
        MsgOpsDialog::Poll { .. } => "Buat polling",
        MsgOpsDialog::Location { .. } => "Kirim lokasi",
        MsgOpsDialog::Contact { .. } => "Kirim kontak",
    }
}

/// Render dialog bila terbuka. Mengembalikan (command untuk worker,
/// pesan galat banner). Dialog tertutup setelah aksi valid dipilih.
pub fn render_msg_ops_dialog(
    ctx: &egui::Context,
    account_id: Option<&str>,
    chats: &[wahadesk_core::Chat],
) -> (Option<AppCommand>, Option<String>) {
    let Some(mut dialog) = load_dialog(ctx) else {
        return (None, None);
    };
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        store_dialog(ctx, None);
        return (None, None);
    }
    let mut cmd: Option<AppCommand> = None;
    let mut banner_err: Option<String> = None;
    let mut close = false;
    let acc = account_id.map(str::to_string);

    egui::Window::new(title_of(&dialog))
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_width(360.0);
            match &mut dialog {
                MsgOpsDialog::Edit {
                    chat_id,
                    message_id,
                    text,
                    error,
                } => {
                    ui.label("Hanya pesan teks sendiri, maksimal 15 menit setelah terkirim.");
                    ui.add(
                        egui::TextEdit::multiline(text)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    );
                    if let Some(e) = error {
                        ui.colored_label(egui::Color32::from_rgb(0xf2, 0x6b, 0x6b), e.as_str());
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Batal").clicked() {
                            close = true;
                        }
                        if ui.button("Simpan edit").clicked() {
                            match crate::message_ops::validate_edit_text(text) {
                                Ok(clean) => match &acc {
                                    Some(a) => {
                                        cmd = Some(AppCommand::EditMessage {
                                            account_id: a.clone(),
                                            chat_id: chat_id.clone(),
                                            message_id: message_id.clone(),
                                            text: clean,
                                        });
                                        close = true;
                                    }
                                    None => {
                                        banner_err =
                                            Some("Akun aktif tidak ditemukan.".into());
                                        close = true;
                                    }
                                },
                                Err(e) => *error = Some(e),
                            }
                        }
                    });
                }
                MsgOpsDialog::ConfirmDelete {
                    chat_id,
                    message_ids,
                    for_everyone,
                } => {
                    if *for_everyone {
                        ui.label(
                            "Pesan akan dihapus untuk semua orang dan diganti \
                             \"Pesan ini dihapus\". Tindakan ini tidak bisa dibatalkan.",
                        );
                    } else {
                        ui.label(
                            "Pesan dihapus untuk Anda. Permintaan hapus untuk saya \
                             dikirim ke WhatsApp, tetapi sinkron ke perangkat lain \
                             tidak terjamin seketika. Ini berbeda dari \
                             \"Sembunyikan di sini\" yang hanya lokal.",
                        );
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Batal").clicked() {
                            close = true;
                        }
                        if ui.button("Hapus").clicked() {
                            match &acc {
                                Some(a) => {
                                    cmd = Some(if *for_everyone {
                                        AppCommand::DeleteMessagesForEveryone {
                                            account_id: a.clone(),
                                            chat_id: chat_id.clone(),
                                            message_ids: message_ids.clone(),
                                        }
                                    } else {
                                        AppCommand::DeleteMessagesForMe {
                                            account_id: a.clone(),
                                            chat_id: chat_id.clone(),
                                            message_ids: message_ids.clone(),
                                        }
                                    });
                                }
                                None => {
                                    banner_err = Some("Akun aktif tidak ditemukan.".into());
                                }
                            }
                            close = true;
                        }
                    });
                }
                MsgOpsDialog::Pin {
                    chat_id,
                    message_id,
                } => {
                    ui.label("Pilih berapa lama pesan disematkan di chat ini (maks. 3 pesan).");
                    for (label, secs) in [
                        ("24 jam", 86_400i64),
                        ("7 hari", 604_800i64),
                        ("30 hari", 2_592_000i64),
                    ] {
                        if ui.button(label).clicked() {
                            match &acc {
                                Some(a) => {
                                    cmd = Some(AppCommand::PinMessage {
                                        account_id: a.clone(),
                                        chat_id: chat_id.clone(),
                                        message_id: message_id.clone(),
                                        duration_secs: Some(secs),
                                    });
                                }
                                None => {
                                    banner_err = Some("Akun aktif tidak ditemukan.".into());
                                }
                            }
                            close = true;
                        }
                    }
                    if ui.button("Batal").clicked() {
                        close = true;
                    }
                }
                MsgOpsDialog::Forward {
                    source_chat_id,
                    message_id,
                    search,
                } => {
                    ui.label("Pilih chat tujuan. Pesan diteruskan asli (bukan salin teks).");
                    ui.add(
                        egui::TextEdit::singleline(search)
                            .hint_text("Cari chat…")
                            .desired_width(f32::INFINITY),
                    );
                    let needle = search.trim().to_lowercase();
                    egui::ScrollArea::vertical()
                        .max_height(280.0)
                        .show(ui, |ui| {
                            let mut shown = 0usize;
                            for chat in chats {
                                if chat.chat_id == *source_chat_id {
                                    continue;
                                }
                                let label = if chat.name.trim().is_empty() {
                                    chat.chat_id.clone()
                                } else {
                                    chat.name.clone()
                                };
                                if !needle.is_empty()
                                    && !label.to_lowercase().contains(&needle)
                                    && !chat.chat_id.to_lowercase().contains(&needle)
                                {
                                    continue;
                                }
                                shown += 1;
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 30.0],
                                        egui::Button::new(label),
                                    )
                                    .clicked()
                                {
                                    match &acc {
                                        Some(a) => {
                                            cmd = Some(AppCommand::ForwardMessage {
                                                account_id: a.clone(),
                                                source_chat_id: source_chat_id.clone(),
                                                dest_chat_id: chat.chat_id.clone(),
                                                message_id: message_id.clone(),
                                            });
                                        }
                                        None => {
                                            banner_err =
                                                Some("Akun aktif tidak ditemukan.".into());
                                        }
                                    }
                                    close = true;
                                }
                            }
                            if shown == 0 {
                                ui.label("Tidak ada chat tujuan yang cocok.");
                            }
                        });
                    if ui.button("Batal").clicked() {
                        close = true;
                    }
                }
                MsgOpsDialog::Poll {
                    chat_id,
                    name,
                    options,
                    multiple,
                    error,
                } => {
                    ui.label("Pertanyaan");
                    ui.add(
                        egui::TextEdit::singleline(name).desired_width(f32::INFINITY),
                    );
                    ui.label("Pilihan (2–12, harus berbeda)");
                    let mut remove_idx: Option<usize> = None;
                    for i in 0..options.len() {
                        ui.horizontal(|ui| {
                            ui.label(format!("{}.", i + 1));
                            ui.add(
                                egui::TextEdit::singleline(&mut options[i])
                                    .desired_width(260.0),
                            );
                            if options.len() > 2 && ui.small_button("Hapus").clicked() {
                                remove_idx = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove_idx {
                        options.remove(i);
                    }
                    if options.len() < 12 && ui.button("Tambah pilihan").clicked() {
                        options.push(String::new());
                    }
                    ui.checkbox(multiple, "Izinkan memilih beberapa jawaban");
                    if let Some(e) = error {
                        ui.colored_label(egui::Color32::from_rgb(0xf2, 0x6b, 0x6b), e.as_str());
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Batal").clicked() {
                            close = true;
                        }
                        if ui.button("Kirim polling").clicked() {
                            match crate::message_ops::validate_poll(name, options, *multiple) {
                                Ok((clean_name, clean_opts, _)) => match &acc {
                                    Some(a) => {
                                        cmd = Some(AppCommand::SendPoll {
                                            account_id: a.clone(),
                                            chat_id: chat_id.clone(),
                                            name: clean_name,
                                            options: clean_opts,
                                            multiple: *multiple,
                                        });
                                        close = true;
                                    }
                                    None => {
                                        banner_err =
                                            Some("Akun aktif tidak ditemukan.".into());
                                        close = true;
                                    }
                                },
                                Err(e) => *error = Some(e),
                            }
                        }
                    });
                }
                MsgOpsDialog::Location {
                    chat_id,
                    lat,
                    lng,
                    name,
                    address,
                    error,
                } => {
                    ui.label(
                        "Masukkan koordinat manual (lintang −90…90, bujur −180…180). \
                         Contoh Jakarta: −6.200000, 106.816666.",
                    );
                    ui.horizontal(|ui| {
                        ui.label("Lintang");
                        ui.add(egui::TextEdit::singleline(lat).desired_width(120.0));
                        ui.label("Bujur");
                        ui.add(egui::TextEdit::singleline(lng).desired_width(120.0));
                    });
                    ui.label("Nama tempat (opsional)");
                    ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
                    ui.label("Alamat (opsional)");
                    ui.add(
                        egui::TextEdit::singleline(address).desired_width(f32::INFINITY),
                    );
                    if let Some(e) = error {
                        ui.colored_label(egui::Color32::from_rgb(0xf2, 0x6b, 0x6b), e.as_str());
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Batal").clicked() {
                            close = true;
                        }
                        if ui.button("Kirim lokasi").clicked() {
                            let parse = |s: &str| {
                                s.trim().replace(',', ".").parse::<f64>().ok()
                            };
                            match (parse(lat), parse(lng)) {
                                (Some(la), Some(lo)) => {
                                    match crate::message_ops::validate_location(la, lo) {
                                        Ok(()) => match &acc {
                                            Some(a) => {
                                                cmd = Some(AppCommand::SendLocation {
                                                    account_id: a.clone(),
                                                    chat_id: chat_id.clone(),
                                                    latitude: la,
                                                    longitude: lo,
                                                    name: name.trim().to_string(),
                                                    address: address.trim().to_string(),
                                                });
                                                close = true;
                                            }
                                            None => {
                                                banner_err = Some(
                                                    "Akun aktif tidak ditemukan.".into(),
                                                );
                                                close = true;
                                            }
                                        },
                                        Err(e) => *error = Some(e),
                                    }
                                }
                                _ => {
                                    *error = Some(
                                        "Koordinat harus berupa angka desimal.".into(),
                                    );
                                }
                            }
                        }
                    });
                }
                MsgOpsDialog::Contact {
                    chat_id,
                    name,
                    phone,
                    error,
                } => {
                    ui.label("Nama kontak");
                    ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
                    ui.label("Nomor WhatsApp (kode negara + nomor, mis. 62812…)");
                    ui.add(egui::TextEdit::singleline(phone).desired_width(f32::INFINITY));
                    if let Some(e) = error {
                        ui.colored_label(egui::Color32::from_rgb(0xf2, 0x6b, 0x6b), e.as_str());
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Batal").clicked() {
                            close = true;
                        }
                        if ui.button("Kirim kontak").clicked() {
                            match crate::message_ops::validate_contact(name, phone) {
                                Ok((clean_name, digits)) => match &acc {
                                    Some(a) => {
                                        cmd = Some(AppCommand::SendContact {
                                            account_id: a.clone(),
                                            chat_id: chat_id.clone(),
                                            name: clean_name,
                                            phone: digits,
                                        });
                                        close = true;
                                    }
                                    None => {
                                        banner_err =
                                            Some("Akun aktif tidak ditemukan.".into());
                                        close = true;
                                    }
                                },
                                Err(e) => *error = Some(e),
                            }
                        }
                    });
                }
            }
        });

    if close {
        store_dialog(ctx, None);
    } else {
        store_dialog(ctx, Some(dialog));
    }
    (cmd, banner_err)
}
