//! Dialog buat grup/komunitas/saluran, gabung via tautan, daftar
//! terblokir, bagian admin grup & blokir/laporkan di drawer.
//! Laporkan nonaktif beralasan: whatsmeow/WAHA tidak punya API report.

use crate::theme::*;
use eframe::egui;
use std::collections::HashSet;
use wahadesk_core::{BlockedContact, EngineCapabilities, GroupMetadata, GroupSettingsUpdate};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateKind {
    Group,
    Community,
    Channel,
    JoinLink,
    BlockedList,
}
impl CreateKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Group => "Grup baru",
            Self::Community => "Komunitas baru",
            Self::Channel => "Saluran baru",
            Self::JoinLink => "Gabung grup via tautan",
            Self::BlockedList => "Kontak terblokir",
        }
    }
    pub fn supported(self, caps: &EngineCapabilities) -> bool {
        match self {
            Self::Group => caps.create_group,
            Self::Community => caps.create_community,
            Self::Channel => caps.create_channel,
            Self::JoinLink => caps.join_group_link,
            Self::BlockedList => caps.blocked_list || caps.block_contact,
        }
    }
    pub fn unsupported_reason(self) -> &'static str {
        match self {
            Self::Group => {
                "Membuat grup belum didukung engine ini (WAHA Remote belum terverifikasi)."
            }
            Self::Community => "Membuat komunitas belum didukung engine ini.",
            Self::Channel => "Membuat saluran belum didukung engine ini.",
            Self::JoinLink => "Gabung via tautan belum didukung engine ini.",
            Self::BlockedList => "Daftar terblokir belum didukung engine ini.",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CreateDialogState {
    pub kind: CreateKind,
    pub name: String,
    pub description: String,
    pub search: String,
    pub selected: HashSet<String>,
    pub join_code: String,
    pub preview: Option<GroupMetadata>,
    /// Grup baru di dalam komunitas ini (dari "+ Tambah grup").
    pub community_jid: Option<String>,
    pub busy: bool,
    pub error: Option<String>,
}
impl CreateDialogState {
    pub fn new(kind: CreateKind) -> Self {
        Self {
            kind,
            name: String::new(),
            description: String::new(),
            search: String::new(),
            selected: HashSet::new(),
            join_code: String::new(),
            preview: None,
            community_jid: None,
            busy: false,
            error: None,
        }
    }
    pub fn can_submit(&self, caps: &EngineCapabilities) -> bool {
        if self.busy || !self.kind.supported(caps) {
            return false;
        }
        match self.kind {
            CreateKind::Group => !self.name.trim().is_empty() && !self.selected.is_empty(),
            CreateKind::Community | CreateKind::Channel => !self.name.trim().is_empty(),
            CreateKind::JoinLink => self.preview.is_some(),
            CreateKind::BlockedList => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateDialogAction {
    None,
    Close,
    Submit,
    PreviewInvite,
    Unblock(String),
}

pub fn render_create_dialog(
    ctx: &egui::Context,
    state: &mut CreateDialogState,
    contacts: &[(String, String)],
    blocked: &[BlockedContact],
    caps: &EngineCapabilities,
) -> CreateDialogAction {
    let mut action = CreateDialogAction::None;
    let mut open = true;
    egui::Window::new(state.kind.title())
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(420.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            if !state.kind.supported(caps) {
                ui.label(rich_regular(state.kind.unsupported_reason(), 13.0, TEXT_SECONDARY));
            }
            if let Some(err) = &state.error {
                ui.label(rich_medium(err.clone(), 13.0, ACCENT_DANGER));
                ui.add_space(6.0);
            }
            match state.kind {
                CreateKind::Group | CreateKind::Community | CreateKind::Channel => {
                    ui.label(rich_medium("Nama", 13.0, TEXT_PRIMARY));
                    ui.add(egui::TextEdit::singleline(&mut state.name).desired_width(f32::INFINITY));
                    ui.add_space(8.0);
                    ui.label(rich_medium("Deskripsi (opsional)", 13.0, TEXT_PRIMARY));
                    ui.add(
                        egui::TextEdit::multiline(&mut state.description)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY),
                    );
                    if state.kind == CreateKind::Group {
                        if state.community_jid.is_some() {
                            ui.add_space(8.0);
                            ui.label(rich_regular(
                                "Grup baru akan dibuat di dalam komunitas ini.",
                                12.0,
                                TEXT_SECONDARY,
                            ));
                        }
                        ui.add_space(10.0);
                        ui.label(rich_medium(
                            format!("Tambah anggota ({})", state.selected.len()),
                            13.0,
                            TEXT_PRIMARY,
                        ));
                        ui.add(
                            egui::TextEdit::singleline(&mut state.search)
                                .hint_text("Cari kontak...")
                                .desired_width(f32::INFINITY),
                        );
                        let query = state.search.trim().to_lowercase();
                        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                            let mut shown = 0;
                            for (jid, name) in contacts {
                                if !query.is_empty() && !name.to_lowercase().contains(&query) {
                                    continue;
                                }
                                shown += 1;
                                let mut checked = state.selected.contains(jid);
                                if ui.checkbox(&mut checked, name).changed() {
                                    if checked {
                                        state.selected.insert(jid.clone());
                                    } else {
                                        state.selected.remove(jid);
                                    }
                                }
                            }
                            if shown == 0 {
                                ui.label(rich_regular(
                                    "Tidak ada kontak yang cocok. Buka chat dengan kontak dulu agar muncul di sini.",
                                    12.5,
                                    TEXT_SECONDARY,
                                ));
                            }
                        });
                    }
                }
                CreateKind::JoinLink => {
                    ui.label(rich_medium("Tautan undangan grup", 13.0, TEXT_PRIMARY));
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut state.join_code)
                            .hint_text("https://chat.whatsapp.com/...")
                            .desired_width(f32::INFINITY),
                    );
                    if resp.changed() {
                        state.preview = None;
                    }
                    ui.add_space(8.0);
                    let can_preview = !state.busy
                        && state.kind.supported(caps)
                        && !state.join_code.trim().is_empty();
                    if ui.add_enabled(can_preview, egui::Button::new("Pratinjau grup")).clicked() {
                        action = CreateDialogAction::PreviewInvite;
                    }
                    if let Some(meta) = &state.preview {
                        ui.add_space(10.0);
                        ui.label(rich_semibold(meta.name.clone(), 15.0, TEXT_BRIGHT));
                        if !meta.description.is_empty() {
                            ui.label(rich_regular(meta.description.clone(), 13.0, TEXT_SECONDARY));
                        }
                        ui.label(rich_regular(
                            format!("{} anggota", meta.participant_count),
                            12.5,
                            TEXT_SECONDARY,
                        ));
                    }
                }
                CreateKind::BlockedList => {
                    if blocked.is_empty() {
                        ui.label(rich_regular("Tidak ada kontak terblokir.", 13.0, TEXT_SECONDARY));
                    }
                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        for contact in blocked {
                            ui.horizontal(|ui| {
                                let label = if contact.name.is_empty() {
                                    contact.phone.clone()
                                } else {
                                    contact.name.clone()
                                };
                                ui.label(rich_medium(label, 13.5, TEXT_PRIMARY));
                                if !contact.phone.is_empty() {
                                    ui.label(rich_regular(contact.phone.clone(), 12.0, TEXT_SECONDARY));
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui
                                        .add_enabled(caps.block_contact && !state.busy, egui::Button::new("Buka blokir"))
                                        .clicked()
                                    {
                                        action = CreateDialogAction::Unblock(contact.jid.clone());
                                    }
                                });
                            });
                        }
                    });
                }
            }
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if ui.button("Batal").clicked() {
                    action = CreateDialogAction::Close;
                }
                if state.kind != CreateKind::BlockedList {
                    let label = match state.kind {
                        CreateKind::Group => "Buat grup",
                        CreateKind::Community => "Buat komunitas",
                        CreateKind::Channel => "Buat saluran",
                        CreateKind::JoinLink => "Gabung",
                        CreateKind::BlockedList => "",
                    };
                    let submit = if state.busy { "Memproses..." } else { label };
                    if ui.add_enabled(state.can_submit(caps), egui::Button::new(submit)).clicked() {
                        action = CreateDialogAction::Submit;
                    }
                }
            });
        });
    if !open {
        action = CreateDialogAction::Close;
    }
    action
}

#[derive(Debug, Clone, Default)]
pub struct GroupAdminUiState {
    pub synced_chat_id: String,
    pub edit_name: String,
    pub edit_description: String,
    pub photo_path: String,
    pub photo_error: Option<String>,
    pub add_search: String,
    pub add_selected: HashSet<String>,
    pub show_add_members: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupAdminAction {
    Participant {
        action: String,
        jid: String,
        name: String,
    },
    AddMembers(Vec<String>),
    Settings(GroupSettingsUpdate),
    FetchInviteLink {
        reset: bool,
    },
}

/// Bagian admin grup di drawer. Kontrol hanya aktif bila admin/superadmin
/// dan capability ada; selain itu terlihat nonaktif beralasan. Engine
/// memeriksa ulang peran server-side.
pub fn render_group_admin_section(
    ui: &mut egui::Ui,
    meta: &GroupMetadata,
    state: &mut GroupAdminUiState,
    contacts: &[(String, String)],
    invite_link: Option<&str>,
    caps: &EngineCapabilities,
) -> Vec<GroupAdminAction> {
    let mut actions = Vec::new();
    if state.synced_chat_id != meta.chat_id {
        state.synced_chat_id = meta.chat_id.clone();
        state.edit_name = meta.name.clone();
        state.edit_description = meta.description.clone();
        state.add_selected.clear();
        state.show_add_members = false;
        state.photo_error = None;
    }
    let enabled = meta.am_admin() && caps.group_admin;
    ui.add_space(12.0);
    ui.label(rich_semibold("Pengaturan grup", 14.5, TEXT_BRIGHT));
    if !caps.group_admin {
        ui.label(rich_regular(
            "Admin grup belum didukung engine ini.",
            12.5,
            TEXT_SECONDARY,
        ));
    } else if !meta.am_admin() {
        ui.label(rich_regular(
            "Hanya admin grup yang dapat mengubah pengaturan dan anggota.",
            12.5,
            TEXT_SECONDARY,
        ));
    }
    ui.add_space(6.0);
    ui.label(rich_medium("Nama grup", 12.5, TEXT_SECONDARY));
    ui.add_enabled(
        enabled,
        egui::TextEdit::singleline(&mut state.edit_name).desired_width(f32::INFINITY),
    );
    ui.label(rich_medium("Deskripsi grup", 12.5, TEXT_SECONDARY));
    ui.add_enabled(
        enabled,
        egui::TextEdit::multiline(&mut state.edit_description)
            .desired_rows(3)
            .desired_width(f32::INFINITY),
    );
    let dirty =
        state.edit_name.trim() != meta.name || state.edit_description.trim() != meta.description;
    if ui
        .add_enabled(
            enabled && dirty && !state.edit_name.trim().is_empty(),
            egui::Button::new("Simpan nama & deskripsi"),
        )
        .clicked()
    {
        actions.push(GroupAdminAction::Settings(GroupSettingsUpdate {
            name: Some(state.edit_name.trim().to_string()),
            description: Some(state.edit_description.trim().to_string()),
            ..Default::default()
        }));
    }
    ui.add_space(8.0);
    ui.label(rich_medium(
        "Foto grup (path berkas JPEG)",
        12.5,
        TEXT_SECONDARY,
    ));
    ui.horizontal(|ui| {
        ui.add_enabled(
            enabled,
            egui::TextEdit::singleline(&mut state.photo_path)
                .hint_text("C:\\...\\foto.jpg")
                .desired_width((ui.available_width() - 170.0).max(80.0)),
        );
        if ui
            .add_enabled(enabled, egui::Button::new("Pilih berkas foto…"))
            .clicked()
        {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Gambar JPEG", &["jpg", "jpeg"])
                .pick_file()
            {
                state.photo_path = path.to_string_lossy().into_owned();
            }
        }
        if ui
            .add_enabled(
                enabled && !state.photo_path.trim().is_empty(),
                egui::Button::new("Atur foto"),
            )
            .clicked()
        {
            match std::fs::read(state.photo_path.trim()) {
                Ok(bytes) if !bytes.is_empty() && bytes.len() <= 5 * 1024 * 1024 => {
                    state.photo_error = None;
                    actions.push(GroupAdminAction::Settings(GroupSettingsUpdate {
                        photo_base64: Some(base64_encode(&bytes)),
                        ..Default::default()
                    }));
                }
                _ => {
                    state.photo_error =
                        Some("Berkas foto tidak terbaca atau lebih dari 5 MB.".into())
                }
            }
        }
        if ui
            .add_enabled(enabled, egui::Button::new("Hapus foto"))
            .clicked()
        {
            actions.push(GroupAdminAction::Settings(GroupSettingsUpdate {
                remove_photo: true,
                ..Default::default()
            }));
        }
    });
    if let Some(err) = &state.photo_error {
        ui.label(rich_medium(err.clone(), 12.5, ACCENT_DANGER));
    }
    ui.add_space(10.0);
    let mut announce = meta.announce_only;
    if ui
        .add_enabled(
            enabled,
            egui::Checkbox::new(&mut announce, "Hanya admin yang dapat mengirim pesan"),
        )
        .changed()
    {
        actions.push(GroupAdminAction::Settings(GroupSettingsUpdate {
            announce_only: Some(announce),
            ..Default::default()
        }));
    }
    let mut locked = meta.locked;
    if ui
        .add_enabled(
            enabled,
            egui::Checkbox::new(&mut locked, "Hanya admin yang dapat mengubah info grup"),
        )
        .changed()
    {
        actions.push(GroupAdminAction::Settings(GroupSettingsUpdate {
            locked: Some(locked),
            ..Default::default()
        }));
    }
    let mut join_approval = meta.join_approval;
    if ui
        .add_enabled(
            enabled,
            egui::Checkbox::new(&mut join_approval, "Setujui anggota baru"),
        )
        .changed()
    {
        actions.push(GroupAdminAction::Settings(GroupSettingsUpdate {
            join_approval: Some(join_approval),
            ..Default::default()
        }));
    }
    let mut member_add_admin = meta.member_add_admin_only;
    if ui
        .add_enabled(
            enabled,
            egui::Checkbox::new(
                &mut member_add_admin,
                "Hanya admin yang dapat menambah anggota",
            ),
        )
        .changed()
    {
        actions.push(GroupAdminAction::Settings(GroupSettingsUpdate {
            member_add_admin_only: Some(member_add_admin),
            ..Default::default()
        }));
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if ui
            .add_enabled(enabled, egui::Button::new("Tautan undangan grup"))
            .clicked()
        {
            actions.push(GroupAdminAction::FetchInviteLink { reset: false });
        }
        if ui
            .add_enabled(enabled, egui::Button::new("Atur ulang tautan"))
            .clicked()
        {
            actions.push(GroupAdminAction::FetchInviteLink { reset: true });
        }
    });
    if let Some(link) = invite_link {
        let mut shown = link.to_string();
        ui.add(egui::TextEdit::singleline(&mut shown).desired_width(f32::INFINITY));
        if ui.button("Salin tautan").clicked() {
            ui.ctx().copy_text(link.to_string());
        }
    }
    ui.add_space(10.0);
    if ui
        .add_enabled(enabled, egui::Button::new("Tambah anggota"))
        .clicked()
    {
        state.show_add_members = !state.show_add_members;
    }
    if state.show_add_members && enabled {
        let member_jids: HashSet<&str> = meta.members.iter().map(|m| m.jid.as_str()).collect();
        ui.add(
            egui::TextEdit::singleline(&mut state.add_search)
                .hint_text("Cari kontak...")
                .desired_width(f32::INFINITY),
        );
        let query = state.add_search.trim().to_lowercase();
        egui::ScrollArea::vertical()
            .max_height(180.0)
            .id_salt("group_add_members")
            .show(ui, |ui| {
                for (jid, name) in contacts {
                    if member_jids.contains(jid.as_str()) {
                        continue;
                    }
                    if !query.is_empty() && !name.to_lowercase().contains(&query) {
                        continue;
                    }
                    let mut checked = state.add_selected.contains(jid);
                    if ui.checkbox(&mut checked, name).changed() {
                        if checked {
                            state.add_selected.insert(jid.clone());
                        } else {
                            state.add_selected.remove(jid);
                        }
                    }
                }
            });
        if ui
            .add_enabled(
                !state.add_selected.is_empty(),
                egui::Button::new(format!("Tambahkan ({})", state.add_selected.len())),
            )
            .clicked()
        {
            actions.push(GroupAdminAction::AddMembers(
                state.add_selected.iter().cloned().collect(),
            ));
            state.add_selected.clear();
            state.show_add_members = false;
        }
    }
    if enabled {
        ui.add_space(10.0);
        ui.label(rich_semibold("Kelola anggota", 13.5, TEXT_BRIGHT));
        for member in &meta.members {
            if member.is_super_admin {
                continue;
            }
            ui.horizontal(|ui| {
                ui.label(rich_regular(
                    if member.name.is_empty() {
                        member.jid.clone()
                    } else {
                        member.name.clone()
                    },
                    13.0,
                    TEXT_PRIMARY,
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Keluarkan").clicked() {
                        actions.push(GroupAdminAction::Participant {
                            action: "remove".into(),
                            jid: member.jid.clone(),
                            name: member.name.clone(),
                        });
                    }
                    if member.is_admin {
                        if ui.small_button("Turunkan admin").clicked() {
                            actions.push(GroupAdminAction::Participant {
                                action: "demote".into(),
                                jid: member.jid.clone(),
                                name: member.name.clone(),
                            });
                        }
                    } else if ui.small_button("Jadikan admin").clicked() {
                        actions.push(GroupAdminAction::Participant {
                            action: "promote".into(),
                            jid: member.jid.clone(),
                            name: member.name.clone(),
                        });
                    }
                });
            });
        }
    }
    actions
}

/// Blokir/laporkan di info kontak 1:1. True bila tombol blokir diklik.
pub fn render_contact_block_section(
    ui: &mut egui::Ui,
    blocked: bool,
    caps: &EngineCapabilities,
) -> bool {
    ui.add_space(12.0);
    let label = if blocked {
        "Buka blokir kontak"
    } else {
        "Blokir kontak"
    };
    let clicked = ui
        .add_enabled(caps.block_contact, egui::Button::new(label))
        .clicked();
    if !caps.block_contact {
        ui.label(rich_regular(
            "Blokir belum didukung engine ini.",
            12.5,
            TEXT_SECONDARY,
        ));
    }
    ui.add_space(6.0);
    ui.add_enabled(false, egui::Button::new("Laporkan kontak"));
    ui.label(rich_regular(
        "Laporkan tidak tersedia di WahaDesk: engine WhatsApp tidak menyediakan API report. Gunakan Blokir, atau laporkan lewat aplikasi WhatsApp di ponsel.",
        12.5,
        TEXT_SECONDARY,
    ));
    clicked
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        out.push(TABLE[(b[0] >> 2) as usize] as char);
        out.push(TABLE[(((b[0] & 3) << 4) | (b[1] >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(((b[1] & 15) << 2) | (b[2] >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(b[2] & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_dialog_requires_name_and_member() {
        let caps = EngineCapabilities::embedded_go();
        let mut state = CreateDialogState::new(CreateKind::Group);
        assert!(!state.can_submit(&caps));
        state.name = "Grup Uji".into();
        assert!(!state.can_submit(&caps));
        state.selected.insert("6281200000001@s.whatsapp.net".into());
        assert!(state.can_submit(&caps));
        assert!(!state.can_submit(&EngineCapabilities::remote_waha_fallback()));
        assert!(!caps.report_contact);
    }

    #[test]
    fn join_dialog_requires_preview() {
        let caps = EngineCapabilities::embedded_go();
        let mut state = CreateDialogState::new(CreateKind::JoinLink);
        state.join_code = "https://chat.whatsapp.com/AbCdEfGhIjKlMnOpQrStUv".into();
        assert!(!state.can_submit(&caps));
        state.preview = Some(GroupMetadata {
            name: "Grup Pratinjau".into(),
            ..Default::default()
        });
        assert!(state.can_submit(&caps));
    }
}
