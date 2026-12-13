use chrono::{Duration, Local, TimeZone, Utc};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration as StdDuration, Instant};
use wahadesk_core::{
    Account, Chat, CommunitySummary, ConnectionKind, EngineHealth, GroupMember, GroupMetadata,
    Message, MessageDirection, SecurityEvent, WahaInstance,
};

use crate::ui::{
    CalendarPickerState, ChatFilter, MediaHubTab, NavTab, RightDrawerMode, StatusItem,
};

pub(crate) const DEMO_INSTANCE_ID: &str = "demo-embedded";
pub(crate) const DEMO_ACCOUNT_ID: &str = "demo-embedded:default";
pub(crate) const DEMO_QR_RAW: &str = "WAHADESK-DEMO-QR-SYNTHETIC-PAIRING-0001";

/// Target screen preset for `--demo-screen <name>` / `WAHADESK_DEMO_SCREEN`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DemoScreen {
    Login,
    FilterGrup,
    #[default]
    Chat,
    InfoGrup,
    Loading,
    Komunitas,
    Diarsipkan,
    Status,
    StatusViewer,
    CariPesan,
    Kalender,
    MenuOpsi,
    FilterLabel,
    MediaHubMedia,
    MediaHubDokumen,
    MediaHubTautan,
    Settings,
    IconSheet,
    StatusBanner,
    MediaPreview,
    Emoji,
    Channels,
}

impl DemoScreen {
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "01" | "login" | "01_login" => Some(Self::Login),
            "02" | "filter_grup" | "02_chat_filter_grup" => Some(Self::FilterGrup),
            "03" | "chat" | "grup_demo" | "03_chat_grup_demo" => Some(Self::Chat),
            "04" | "info_grup" | "group_info" | "04_info_grup" => Some(Self::InfoGrup),
            "05" | "loading" | "05_loading_sinkronisasi" => Some(Self::Loading),
            "06" | "komunitas" | "communities" | "06_komunitas" => Some(Self::Komunitas),
            "07" | "diarsipkan" | "archived" | "07_diarsipkan" => Some(Self::Diarsipkan),
            "08" | "status" | "08_status_daftar" => Some(Self::Status),
            "09" | "status_viewer" | "09_status_viewer" => Some(Self::StatusViewer),
            "10" | "cari_pesan" | "search" | "10_cari_pesan" => Some(Self::CariPesan),
            "11" | "kalender" | "calendar" | "11_cari_pesan_kalender" => Some(Self::Kalender),
            "12" | "menu_opsi" | "menu" | "12_menu_opsi_chat" => Some(Self::MenuOpsi),
            "13" | "filter_label" | "labels" | "13_filter_daftar_label" => Some(Self::FilterLabel),
            "14" | "media_hub" | "media" | "14_media_hub_media" => Some(Self::MediaHubMedia),
            "15" | "dokumen" | "media_hub_dokumen" | "15_media_hub_dokumen" => {
                Some(Self::MediaHubDokumen)
            }
            "16" | "tautan" | "media_hub_tautan" | "16_media_hub_tautan" => {
                Some(Self::MediaHubTautan)
            }
            "settings" | "setelan" => Some(Self::Settings),
            "icon_sheet" | "design_sheet" | "f1" => Some(Self::IconSheet),
            "status_banner" | "l26" | "banner" => Some(Self::StatusBanner),
            "media_preview" | "preview_media" => Some(Self::MediaPreview),
            "emoji" => Some(Self::Emoji),
            "channels" | "saluran" | "kanal" => Some(Self::Channels),
            _ => None,
        }
    }
}

/// Konfigurasi mode demo + harness visual (screenshot baseline UI chat).
///
/// `screenshot` dan `window` HANYA aktif bersama mode demo: flag
/// `--screenshot` / `--window` tanpa `--demo` (atau env demo) diabaikan
/// karena `parse_demo_config` mengembalikan `None`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct DemoConfig {
    pub(crate) screen: DemoScreen,
    /// `--screenshot=<path.png>` / `WAHADESK_SCREENSHOT`: render beberapa
    /// frame, simpan PNG, lalu tutup jendela (lihat `ScreenshotHarness`).
    pub(crate) screenshot: Option<PathBuf>,
    /// `--window=1440x900` / `WAHADESK_WINDOW`: ukuran inner jendela (poin logis).
    pub(crate) window: Option<(u32, u32)>,
}

impl DemoConfig {
    pub(crate) fn new(screen: DemoScreen) -> Self {
        Self {
            screen,
            ..Default::default()
        }
    }
}

/// Parse `1440x900` (juga menerima `1440X900`). `None` bila format salah / nol.
pub(crate) fn parse_window_size(raw: &str) -> Option<(u32, u32)> {
    let (w, h) = raw.trim().split_once(['x', 'X'])?;
    let w: u32 = w.trim().parse().ok()?;
    let h: u32 = h.trim().parse().ok()?;
    if w == 0 || h == 0 {
        None
    } else {
        Some((w, h))
    }
}

/// Parses `--demo` / `--demo-screen <name>` CLI flags and `WAHADESK_DEMO` / `WAHADESK_DEMO_SCREEN` env vars.
/// Juga `--screenshot=<path.png>` / `WAHADESK_SCREENSHOT` dan
/// `--window=1440x900` / `WAHADESK_WINDOW` (CLI menang atas env; keduanya
/// hanya berlaku bila mode demo aktif).
pub(crate) fn parse_demo_config(
    args: &[String],
    env_demo: Option<&str>,
    env_screen: Option<&str>,
    env_screenshot: Option<&str>,
    env_window: Option<&str>,
) -> Option<DemoConfig> {
    let mut enabled = env_demo
        .map(|v| {
            let trimmed = v.trim();
            !trimmed.is_empty() && trimmed != "0" && !trimmed.eq_ignore_ascii_case("false")
        })
        .unwrap_or(false);
    let mut screen = env_screen
        .and_then(DemoScreen::parse)
        .unwrap_or(DemoScreen::Chat);
    let mut screenshot: Option<PathBuf> = env_screenshot
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let mut window: Option<(u32, u32)> = env_window.and_then(parse_window_size);

    let mut i = 1usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--demo" {
            enabled = true;
        } else if let Some(val) = arg.strip_prefix("--demo-screen=") {
            enabled = true;
            if let Some(parsed) = DemoScreen::parse(val) {
                screen = parsed;
            }
        } else if arg == "--demo-screen" {
            enabled = true;
            if let Some(next) = args.get(i + 1) {
                if let Some(parsed) = DemoScreen::parse(next) {
                    screen = parsed;
                }
                i += 1;
            }
        } else if let Some(val) = arg.strip_prefix("--screenshot=") {
            if !val.trim().is_empty() {
                screenshot = Some(PathBuf::from(val.trim()));
            }
        } else if arg == "--screenshot" {
            if let Some(next) = args.get(i + 1) {
                if !next.trim().is_empty() {
                    screenshot = Some(PathBuf::from(next.trim()));
                }
                i += 1;
            }
        } else if let Some(val) = arg.strip_prefix("--window=") {
            if let Some(parsed) = parse_window_size(val) {
                window = Some(parsed);
            }
        } else if arg == "--window" {
            if let Some(next) = args.get(i + 1) {
                if let Some(parsed) = parse_window_size(next) {
                    window = Some(parsed);
                }
                i += 1;
            }
        }
        i += 1;
    }

    if enabled {
        Some(DemoConfig {
            screen,
            screenshot,
            window,
        })
    } else {
        None
    }
}

/// Harness screenshot baseline visual: tunggu UI settle, minta screenshot
/// egui, simpan PNG, tutup jendela.
///
/// Dipanggil sekali per frame SETELAH UI dirender (di `main.rs` lewat
/// wrapper `eframe::App`, jadi `app_state.rs` tidak perlu hook apa pun).
/// egui 0.31: `ViewportCommand::Screenshot` (unit variant) dan hasilnya
/// tiba sebagai `egui::Event::Screenshot { image, .. }` pada frame berikut.
pub(crate) struct ScreenshotHarness {
    path: PathBuf,
    started: Option<Instant>,
    frames: u32,
    requested: bool,
    frames_since_request: u32,
    done: bool,
}

/// Frame minimum sebelum capture agar animasi masuk & tekstur settle.
const SCREENSHOT_SETTLE_FRAMES: u32 = 30;
/// Waktu minimum sebelum capture (jaga-jaga bila fps sangat tinggi).
const SCREENSHOT_SETTLE_MIN: StdDuration = StdDuration::from_millis(500);
/// Batas tunggu event screenshot setelah request; lewat ini jendela ditutup
/// dengan pesan error agar harness tidak menggantung di CI/skrip.
const SCREENSHOT_TIMEOUT_FRAMES: u32 = 600;

impl ScreenshotHarness {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            started: None,
            frames: 0,
            requested: false,
            frames_since_request: 0,
            done: false,
        }
    }

    /// Satu langkah harness per frame. Panggil setelah render UI.
    pub(crate) fn tick(&mut self, ctx: &egui::Context) {
        if self.done {
            return;
        }
        // Selalu minta repaint: tanpa input pengguna egui bisa berhenti
        // menggambar sebelum settle/capture selesai.
        ctx.request_repaint();

        if self.requested {
            self.frames_since_request += 1;
            let captured = ctx.input(|input| {
                input.events.iter().find_map(|event| match event {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            if let Some(image) = captured {
                match save_screenshot_png(&self.path, &image) {
                    Ok(()) => eprintln!(
                        "[wahadesk-screenshot] tersimpan: {} ({}x{} px)",
                        self.path.display(),
                        image.size[0],
                        image.size[1]
                    ),
                    Err(err) => eprintln!(
                        "[wahadesk-screenshot] GAGAL menyimpan {}: {err}",
                        self.path.display()
                    ),
                }
                self.done = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            if self.frames_since_request > SCREENSHOT_TIMEOUT_FRAMES {
                eprintln!(
                    "[wahadesk-screenshot] GAGAL: Event::Screenshot tidak tiba dalam {} frame; menutup jendela",
                    SCREENSHOT_TIMEOUT_FRAMES
                );
                self.done = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }

        let started = *self.started.get_or_insert_with(Instant::now);
        self.frames += 1;
        if self.frames >= SCREENSHOT_SETTLE_FRAMES && started.elapsed() >= SCREENSHOT_SETTLE_MIN {
            self.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
    }
}

pub(crate) fn save_screenshot_png(path: &std::path::Path, img: &egui::ColorImage) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("buat direktori {}: {e}", parent.display()))?;
        }
    }
    let [width, height] = img.size;
    // Color32 tersimpan premultiplied; screenshot jendela opak (alpha 255)
    // sehingga to_array() identik dengan RGBA biasa.
    let mut rgba = Vec::with_capacity(width * height * 4);
    for pixel in &img.pixels {
        rgba.extend_from_slice(&pixel.to_array());
    }
    // Kompresi terbaik + filter adaptif: PNG bukti UI (banyak bidang
    // datar) menyusut jauh dibanding encoder bawaan, layak di-commit.
    let file = std::fs::File::create(path)
        .map_err(|e| format!("buat file {}: {e}", path.display()))?;
    let encoder = image::codecs::png::PngEncoder::new_with_quality(
        std::io::BufWriter::new(file),
        image::codecs::png::CompressionType::Best,
        image::codecs::png::FilterType::Adaptive,
    );
    image::ImageEncoder::write_image(
        encoder,
        &rgba,
        width as u32,
        height as u32,
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|e| e.to_string())
}

/// Complete in-memory synthetic dataset used by Demo Mode (`F0-05`).
/// Never opens SQLite, OS Keyring, or any network/engine process.
pub(crate) struct DemoStore {
    pub(crate) messages_by_chat: HashMap<String, Vec<Message>>,
    next_msg_seq: u64,
}

pub(crate) struct DemoSnapshot {
    pub(crate) instances: Vec<WahaInstance>,
    pub(crate) accounts: Vec<Account>,
    pub(crate) chats: Vec<Chat>,
    pub(crate) selected_account_id: String,
    pub(crate) selected_chat_id: String,
    pub(crate) messages: Vec<Message>,
    pub(crate) statuses: Vec<StatusItem>,
    pub(crate) security_events: Vec<SecurityEvent>,
    pub(crate) favorite_chats: HashSet<String>,
    pub(crate) muted_chats: HashSet<String>,
    pub(crate) chat_labels: HashMap<String, HashSet<String>>,
    pub(crate) group_metadata: HashMap<String, GroupMetadata>,
    pub(crate) communities: Vec<CommunitySummary>,
    pub(crate) store: DemoStore,
}

impl DemoStore {
    pub(crate) fn messages_for(&self, chat_id: &str) -> Vec<Message> {
        self.messages_by_chat
            .get(chat_id)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn append_outbound(
        &mut self,
        account_id: &str,
        chat_id: &str,
        text: &str,
        reply_to: Option<crate::worker::ReplyTarget>,
    ) -> Message {
        self.next_msg_seq += 1;
        let now_ts = Local::now().timestamp();
        let (quoted_id, quoted_sender, quoted_body) = match reply_to {
            Some(rt) => (
                Some(rt.message_id),
                Some(rt.display_name),
                Some(rt.quoted_body),
            ),
            None => (None, None, None),
        };
        let msg = Message {
            account_id: account_id.to_string(),
            message_id: format!("demo-out-{}", self.next_msg_seq),
            chat_id: chat_id.to_string(),
            direction: MessageDirection::Outbound,
            msg_type: "text".to_string(),
            body: text.to_string(),
            media_ref: None,
            ack: 2,
            timestamp: now_ts,
            is_edited: false,
            is_revoked: false,
            sender_jid: Some("628000000000@s.whatsapp.net".to_string()),
            sender_name: Some("Anda".to_string()),
            sender_phone: Some("+62 800-0000-0000".to_string()),
            quoted_id,
            quoted_sender,
            quoted_body,
            reaction: None,
            ..Default::default()
        };
        self.messages_by_chat
            .entry(chat_id.to_string())
            .or_default()
            .push(msg.clone());
        msg
    }

    /// Demo sticker send (issue 5): local outbound sticker message.
    pub(crate) fn append_outbound_sticker(
        &mut self,
        account_id: &str,
        chat_id: &str,
        sha256: &str,
    ) -> Message {
        self.next_msg_seq += 1;
        let msg = Message {
            account_id: account_id.to_string(),
            message_id: format!("demo-sticker-out-{}", self.next_msg_seq),
            chat_id: chat_id.to_string(),
            direction: MessageDirection::Outbound,
            msg_type: "sticker".to_string(),
            body: "[Stiker]".to_string(),
            media_ref: Some(sha256.to_string()),
            ack: 2,
            timestamp: Local::now().timestamp(),
            sender_name: Some("Anda".to_string()),
            ..Default::default()
        };
        self.messages_by_chat
            .entry(chat_id.to_string())
            .or_default()
            .push(msg.clone());
        msg
    }

    pub(crate) fn react_message(&mut self, chat_id: &str, message_id: &str, emoji: &str) {
        if let Some(list) = self.messages_by_chat.get_mut(chat_id) {
            if let Some(m) = list.iter_mut().find(|m| m.message_id == message_id) {
                m.reaction = Some(emoji.to_string());
            }
        }
    }

    pub(crate) fn search_messages(&self, query: &str) -> Vec<Message> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<Message> = self
            .messages_by_chat
            .values()
            .flatten()
            .filter(|m| m.body.to_ascii_lowercase().contains(&q))
            .cloned()
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.timestamp));
        out
    }
}

pub(crate) fn build_demo_snapshot() -> DemoSnapshot {
    let now_utc = Utc::now();
    let now_ts = Local::now().timestamp();
    let day = 86_400_i64;
    // Timestamp deterministik hari ini pukul HH:MM waktu lokal, agar
    // screenshot demo sebanding 1:1 dengan golden FigCraft (layar 03:
    // 19.52 / 19.55 / 19.57) kapan pun harness dijalankan.
    let today_ts = |hour: u32, minute: u32| -> i64 {
        Local::now()
            .date_naive()
            .and_hms_opt(hour, minute, 0)
            .and_then(|naive| Local.from_local_datetime(&naive).earliest())
            .map(|dt| dt.timestamp())
            .unwrap_or(now_ts)
    };

    let instances = vec![WahaInstance {
        id: DEMO_INSTANCE_ID.to_string(),
        name: "Demo Engine (Sintetis)".to_string(),
        base_url: "http://127.0.0.1:0".to_string(),
        kind: ConnectionKind::Local,
        keyring_entry: "demo-unused".to_string(),
        custom_ca_pem_path: None,
        active: true,
        created_at: now_utc - Duration::days(3),
    }];

    let accounts = vec![Account {
        id: DEMO_ACCOUNT_ID.to_string(),
        instance_id: DEMO_INSTANCE_ID.to_string(),
        session_name: "default".to_string(),
        me_id: Some("628000000000@s.whatsapp.net".to_string()),
        display_name: Some("@pengguna_demo".to_string()),
        status: "WORKING".to_string(),
        engine_name: Some("DEMO-SYNTHETIC".to_string()),
        read_only: false,
        updated_at: now_utc,
    }];

    let chat_grup_demo = "120363000000000001@g.us".to_string();
    let chat_dev_pinned = "120363000000000002@g.us".to_string();
    let chat_self = "628000000000@s.whatsapp.net".to_string();
    let chat_project = "120363000000000003@g.us".to_string();
    let chat_talent = "120363000000000004@g.us".to_string();
    let chat_bandung = "120363000000000005@g.us".to_string();
    let chat_budi = "628000000006@s.whatsapp.net".to_string();
    let chat_study = "120363000000000007@g.us".to_string();
    let chat_archived_1 = "120363000000000008@g.us".to_string();
    let chat_archived_2 = "628000000009@s.whatsapp.net".to_string();
    let chat_channel = "120363000000000010@newsletter".to_string();
    let chat_grup_demo2 = "120363000000000011@g.us".to_string();
    let chat_ruang_kerja_demo = "120363000000000012@g.us".to_string();

    let chats = vec![
        Chat {
            account_id: DEMO_ACCOUNT_ID.to_string(),
            chat_id: chat_dev_pinned.clone(),
            name: "Grup Pengembang Demo".to_string(),
            unread_count: 0,
            last_message_ts: Some(today_ts(20, 4)),
            last_message_preview: Some("~Admin: Update jadwal meetup bulan ini...".to_string()),
            picture_ref: None,
            is_archived: false,
            is_pinned: true,
            is_channel: false,
            ..Default::default()
        },
        Chat {
            account_id: DEMO_ACCOUNT_ID.to_string(),
            chat_id: chat_self.clone(),
            name: "@pengguna_demo (Anda)".to_string(),
            unread_count: 0,
            last_message_ts: Some(today_ts(19, 59)),
            last_message_preview: Some("Foto catatan sprint Q4".to_string()),
            last_message_from_me: Some(true),
            last_message_ack: Some(3),
            picture_ref: None,
            is_archived: false,
            is_pinned: true,
            is_channel: false,
            ..Default::default()
        },
        Chat {
            account_id: DEMO_ACCOUNT_ID.to_string(),
            chat_id: chat_grup_demo.clone(),
            name: "Grup Demo Komunitas".to_string(),
            unread_count: 1,
            last_message_ts: Some(today_ts(19, 57)),
            last_message_preview: Some(
                "~Dedi: wajib bikin issue biar binary nya kecil...".to_string(),
            ),
            picture_ref: None,
            is_archived: false,
            is_pinned: false,
            is_channel: false,
            community_jid: Some("120363000000000099@g.us".to_string()),
            description: Some(
                "Grup utama komunitas komunitas demo — diskusi Rust, UI, & engineering."
                    .to_string(),
            ),
            participant_count: 148,
            is_favorite: true,
            ..Default::default()
        },
        Chat {
            account_id: DEMO_ACCOUNT_ID.to_string(),
            chat_id: chat_project.clone(),
            name: "Pameran Proyek Demo".to_string(),
            unread_count: 0,
            last_message_ts: Some(today_ts(19, 41)),
            last_message_preview: Some("~Fajar: barusan deploy v2.1 ke staging!".to_string()),
            picture_ref: None,
            is_archived: false,
            is_pinned: false,
            is_channel: false,
            community_jid: Some("120363000000000099@g.us".to_string()),
            participant_count: 42,
            ..Default::default()
        },
        Chat {
            account_id: DEMO_ACCOUNT_ID.to_string(),
            chat_id: chat_talent.clone(),
            name: "Komunitas Kafe Demo".to_string(),
            unread_count: 4,
            last_message_ts: Some(today_ts(18, 36)),
            last_message_preview: Some("Lowongan Rust Desktop Engineer Remote...".to_string()),
            picture_ref: None,
            is_archived: false,
            is_pinned: false,
            is_channel: false,
            ..Default::default()
        },
        Chat {
            account_id: DEMO_ACCOUNT_ID.to_string(),
            chat_id: chat_grup_demo2.clone(),
            name: "Grup Demo Komunitas #2".to_string(),
            unread_count: 0,
            last_message_ts: Some(today_ts(17, 20)),
            last_message_preview: Some(
                "~Fajar: thread lanjutan diskusi ukuran binary...".to_string(),
            ),
            picture_ref: None,
            is_archived: false,
            is_pinned: false,
            is_channel: false,
            community_jid: Some("120363000000000099@g.us".to_string()),
            participant_count: 96,
            ..Default::default()
        },
        Chat {
            account_id: DEMO_ACCOUNT_ID.to_string(),
            chat_id: chat_bandung.clone(),
            name: "#KomunitasKota Demo".to_string(),
            unread_count: 7,
            last_message_ts: Some(today_ts(16, 5)),
            last_message_preview: Some("~Maya: besok jadi di alun-alun jam 10?".to_string()),
            picture_ref: None,
            is_archived: false,
            is_pinned: false,
            is_channel: false,
            ..Default::default()
        },
        Chat {
            account_id: DEMO_ACCOUNT_ID.to_string(),
            chat_id: chat_ruang_kerja_demo.clone(),
            name: "Ruang Kerja Demo".to_string(),
            unread_count: 0,
            last_message_ts: Some(today_ts(15, 12)),
            last_message_preview: Some(
                "~Admin: jadwal coworking minggu ini sudah dibuka".to_string(),
            ),
            picture_ref: None,
            is_archived: false,
            is_pinned: false,
            is_channel: false,
            participant_count: 57,
            ..Default::default()
        },
        Chat {
            account_id: DEMO_ACCOUNT_ID.to_string(),
            chat_id: chat_study.clone(),
            name: "Kelompok Belajar Demo".to_string(),
            unread_count: 0,
            last_message_ts: Some(today_ts(21, 30) - day),
            last_message_preview: Some("Materi algoritma sudah diupload ke Drive".to_string()),
            last_message_from_me: Some(true),
            last_message_ack: Some(2),
            picture_ref: None,
            is_archived: false,
            is_pinned: false,
            is_channel: false,
            ..Default::default()
        },
        Chat {
            account_id: DEMO_ACCOUNT_ID.to_string(),
            chat_id: chat_budi.clone(),
            name: "Joko Contoh".to_string(),
            unread_count: 2,
            last_message_ts: Some(today_ts(19, 15) - day),
            last_message_preview: Some("Siap, invoice bulan ini sudah dikirim ya".to_string()),
            picture_ref: None,
            is_archived: false,
            is_pinned: false,
            is_channel: false,
            ..Default::default()
        },
        Chat {
            account_id: DEMO_ACCOUNT_ID.to_string(),
            chat_id: chat_archived_1.clone(),
            name: "KELAS DEMO 12".to_string(),
            unread_count: 2,
            last_message_ts: Some(now_ts - 5 * day),
            last_message_preview: Some("~Ketua: pengumpulan tugas akhir Jumat".to_string()),
            picture_ref: None,
            is_archived: true,
            is_pinned: false,
            is_channel: false,
            ..Default::default()
        },
        Chat {
            account_id: DEMO_ACCOUNT_ID.to_string(),
            chat_id: chat_archived_2.clone(),
            name: "Arsip Vendor Demo".to_string(),
            unread_count: 0,
            last_message_ts: Some(now_ts - 12 * day),
            last_message_preview: Some("Terima kasih atas kerja samanya".to_string()),
            picture_ref: None,
            is_archived: true,
            is_pinned: false,
            is_channel: false,
            ..Default::default()
        },
        Chat {
            account_id: DEMO_ACCOUNT_ID.to_string(),
            chat_id: chat_channel.clone(),
            name: "Info Rust Demo".to_string(),
            unread_count: 3,
            last_message_ts: Some(now_ts - 4_800),
            last_message_preview: Some("Rilis toolchain terbaru sudah tersedia!".to_string()),
            picture_ref: None,
            is_archived: false,
            is_pinned: false,
            is_channel: true,
            ..Default::default()
        },
    ];

    let mut messages_by_chat: HashMap<String, Vec<Message>> = HashMap::new();

    // Layar 03 FigCraft: Andi (quote Gi) 19.52 -> Gi 19.55 ->
    // banner "1 pesan belum dibaca" (chat_initial_unread = 1 di app_state,
    // banner tampil sebelum pesan terakhir) -> Muh (quote Andi) 19.57.
    messages_by_chat.insert(
        chat_grup_demo.clone(),
        vec![
            Message {
                account_id: DEMO_ACCOUNT_ID.to_string(),
                message_id: "demo-vd-1".to_string(),
                chat_id: chat_grup_demo.clone(),
                direction: MessageDirection::Inbound,
                msg_type: "text".to_string(),
                body: "Kalau strip symbols + lto = true + opt-level = 'z' bisa turun sampai sekitar 12 MB."
                    .to_string(),
                media_ref: None,
                ack: 3,
                timestamp: today_ts(19, 52),
                is_edited: false,
                is_revoked: false,
                sender_jid: Some("628000000002@s.whatsapp.net".to_string()),
                sender_name: Some("Andi Contoh".to_string()),
                sender_phone: Some("+62 800-0000-0002".to_string()),
                // Pesan asli Gi berada di luar rentang tampil layar 03.
                quoted_id: None,
                quoted_sender: Some("~ Gi".to_string()),
                quoted_body: Some(
                    "Kalau build release pakai egui + Rust biasanya binary-nya berapa MB?"
                        .to_string(),
                ),
                reaction: None,
                ..Default::default()
            },
            Message {
                account_id: DEMO_ACCOUNT_ID.to_string(),
                message_id: "demo-vd-2".to_string(),
                chat_id: chat_grup_demo.clone(),
                direction: MessageDirection::Inbound,
                msg_type: "text".to_string(),
                body: "Mantap banget, berarti masih jauh lebih ringan dibanding Electron ya."
                    .to_string(),
                media_ref: None,
                ack: 3,
                timestamp: today_ts(19, 55),
                is_edited: false,
                is_revoked: false,
                sender_jid: Some("628000000001@s.whatsapp.net".to_string()),
                sender_name: Some("Rani".to_string()),
                sender_phone: Some("+62 800-0000-0001".to_string()),
                quoted_id: None,
                quoted_sender: None,
                quoted_body: None,
                reaction: None,
                ..Default::default()
            },
            Message {
                account_id: DEMO_ACCOUNT_ID.to_string(),
                message_id: "demo-vd-3".to_string(),
                chat_id: chat_grup_demo.clone(),
                direction: MessageDirection::Inbound,
                msg_type: "text".to_string(),
                body: "wajib bikin issue biar binary nya kecil wkwk".to_string(),
                media_ref: None,
                ack: 2,
                timestamp: today_ts(19, 57),
                is_edited: false,
                is_revoked: false,
                sender_jid: Some("628000000003@s.whatsapp.net".to_string()),
                sender_name: Some("Dedi".to_string()),
                sender_phone: Some("+62 800-0000-0003".to_string()),
                quoted_id: Some("demo-vd-1".to_string()),
                quoted_sender: Some("~ Andi Contoh".to_string()),
                quoted_body: Some(
                    "Kalau strip symbols + lto = true + opt-level = 'z'...".to_string(),
                ),
                reaction: None,
                ..Default::default()
            },
        ],
    );

    messages_by_chat.insert(
        chat_budi.clone(),
        vec![
            Message {
                account_id: DEMO_ACCOUNT_ID.to_string(),
                message_id: "demo-bd-1".to_string(),
                chat_id: chat_budi.clone(),
                direction: MessageDirection::Inbound,
                msg_type: "document".to_string(),
                body: "Invoice_Desember_2026.docx".to_string(),
                file_name: Some("Invoice_Desember_2026.docx".to_string()),
                file_size: Some(20_480),
                mime_type: Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document".to_string()),
                media_ref: None,
                ack: 3,
                timestamp: now_ts - 12_000,
                is_edited: false,
                is_revoked: false,
                sender_jid: Some(chat_budi.clone()),
                sender_name: Some("Joko Contoh".to_string()),
                sender_phone: Some("+62 800-0000-0006".to_string()),
                quoted_id: None,
                quoted_sender: None,
                quoted_body: None,
                reaction: None,
                ..Default::default()
            },
            Message {
                account_id: DEMO_ACCOUNT_ID.to_string(),
                message_id: "demo-bd-2".to_string(),
                chat_id: chat_budi.clone(),
                direction: MessageDirection::Inbound,
                msg_type: "text".to_string(),
                body: "Siap, invoice bulan ini sudah dikirim ya. Detail lihat di https://example.com/demo-invoice"
                    .to_string(),
                media_ref: None,
                ack: 2,
                timestamp: now_ts - 11_200,
                is_edited: false,
                is_revoked: false,
                sender_jid: Some(chat_budi.clone()),
                sender_name: Some("Joko Contoh".to_string()),
                sender_phone: Some("+62 800-0000-0006".to_string()),
                quoted_id: None,
                quoted_sender: None,
                quoted_body: None,
                reaction: Some("👍".to_string()),
                ..Default::default()
            },
            Message {
                account_id: DEMO_ACCOUNT_ID.to_string(),
                message_id: "demo-media-photo".to_string(),
                chat_id: chat_budi.clone(),
                direction: MessageDirection::Inbound,
                msg_type: "image".to_string(),
                body: "Foto catatan sprint (demo)".to_string(),
                mime_type: Some("image/jpeg".to_string()),
                timestamp: now_ts - 10_000,
                ack: 3,
                sender_jid: Some(chat_budi.clone()),
                sender_name: Some("Joko Contoh".to_string()),
                ..Default::default()
            },
            Message {
                account_id: DEMO_ACCOUNT_ID.to_string(),
                message_id: "demo-media-video".to_string(),
                chat_id: chat_budi.clone(),
                direction: MessageDirection::Inbound,
                msg_type: "video".to_string(),
                body: "[Video] Demo fitur preview".to_string(),
                mime_type: Some("video/mp4".to_string()),
                duration_s: Some(65),
                timestamp: now_ts - 9_000,
                ack: 3,
                sender_jid: Some(chat_budi.clone()),
                sender_name: Some("Joko Contoh".to_string()),
                ..Default::default()
            },
            Message {
                account_id: DEMO_ACCOUNT_ID.to_string(),
                message_id: "demo-media-gif".to_string(),
                chat_id: chat_budi.clone(),
                direction: MessageDirection::Outbound,
                msg_type: "gif".to_string(),
                body: "[GIF] Reaksi demo".to_string(),
                mime_type: Some("video/mp4".to_string()),
                duration_s: Some(4),
                timestamp: now_ts - 8_000,
                ack: 3,
                ..Default::default()
            },
            Message {
                account_id: DEMO_ACCOUNT_ID.to_string(),
                message_id: "demo-media-failed".to_string(),
                chat_id: chat_budi.clone(),
                direction: MessageDirection::Inbound,
                msg_type: "image".to_string(),
                body: "Foto lama (demo gagal dimuat)".to_string(),
                mime_type: Some("image/jpeg".to_string()),
                timestamp: now_ts - 7_000,
                ack: 3,
                sender_jid: Some(chat_budi.clone()),
                sender_name: Some("Joko Contoh".to_string()),
                ..Default::default()
            },
        ],
    );

    messages_by_chat.insert(
        chat_dev_pinned.clone(),
        vec![Message {
            account_id: DEMO_ACCOUNT_ID.to_string(),
            message_id: "demo-dev-1".to_string(),
            chat_id: chat_dev_pinned.clone(),
            direction: MessageDirection::Inbound,
            msg_type: "text".to_string(),
            body: "Update jadwal meetup bulan ini: Sabtu pukul 10.00 WIB, RSVP di https://example.com/meetup"
                .to_string(),
            media_ref: None,
            ack: 3,
            timestamp: now_ts - 600,
            is_edited: false,
            is_revoked: false,
            sender_jid: Some("628000000004@s.whatsapp.net".to_string()),
            sender_name: Some("Admin".to_string()),
            sender_phone: Some("+62 800-0000-0004".to_string()),
            quoted_id: None,
            quoted_sender: None,
            quoted_body: None,
            reaction: None,
            ..Default::default()
        }],
    );

    messages_by_chat.insert(
        chat_archived_1.clone(),
        vec![Message {
            account_id: DEMO_ACCOUNT_ID.to_string(),
            message_id: "demo-arc-1".to_string(),
            chat_id: chat_archived_1.clone(),
            direction: MessageDirection::Inbound,
            msg_type: "text".to_string(),
            body: "Pengumpulan tugas akhir paling lambat hari Jumat pukul 23.59.".to_string(),
            media_ref: None,
            ack: 2,
            timestamp: now_ts - 5 * day,
            is_edited: false,
            is_revoked: false,
            sender_jid: Some("628000000008@s.whatsapp.net".to_string()),
            sender_name: Some("Ketua".to_string()),
            sender_phone: Some("+62 800-0000-0008".to_string()),
            quoted_id: None,
            quoted_sender: None,
            quoted_body: None,
            reaction: None,
            ..Default::default()
        }],
    );

    let statuses = vec![
        StatusItem {
            id: "demo-st-1".to_string(),
            sender_jid: "628000000011@s.whatsapp.net".to_string(),
            name: "Malik Demo".to_string(),
            timestamp_label: "Hari ini pukul 20.32".to_string(),
            caption: "Selesai benchmark build WahaDesk mode demo!".to_string(),
            msg_type: "text".to_string(),
            media_path: None,
            accent: egui::Color32::from_rgb(0x24, 0x4A, 0x3E),
            viewed: false,
        },
        StatusItem {
            id: "demo-st-2".to_string(),
            sender_jid: "628000000012@s.whatsapp.net".to_string(),
            name: "Maya Demo".to_string(),
            timestamp_label: "Hari ini pukul 18.10".to_string(),
            caption: "Ngopi sore sambil review desain FigCraft".to_string(),
            msg_type: "text".to_string(),
            media_path: None,
            accent: egui::Color32::from_rgb(0x33, 0x41, 0x55),
            viewed: true,
        },
    ];

    let security_events = vec![SecurityEvent {
        id: "demo-sec-1".to_string(),
        event_type: "demo_mode_started".to_string(),
        instance_id: Some(DEMO_INSTANCE_ID.to_string()),
        outcome: "ok".to_string(),
        metadata_redacted: "Mode demo sintetis aktif tanpa koneksi eksternal".to_string(),
        created_at: now_utc,
    }];

    let mut favorite_chats = HashSet::new();
    favorite_chats.insert(chat_grup_demo.clone());
    favorite_chats.insert(chat_budi.clone());

    let mut muted_chats = HashSet::new();
    muted_chats.insert(chat_bandung);

    let mut chat_labels: HashMap<String, HashSet<String>> = HashMap::new();
    chat_labels
        .entry(chat_budi)
        .or_default()
        .insert("Menunggu pembayaran".to_string());
    chat_labels
        .entry(chat_grup_demo.clone())
        .or_default()
        .insert("Penting".to_string());

    let initial_messages = messages_by_chat
        .get(&chat_grup_demo)
        .cloned()
        .unwrap_or_default();

    let comm_demo_jid = "120363000000000099@g.us".to_string();
    let mut group_metadata: HashMap<String, GroupMetadata> = HashMap::new();
    group_metadata.insert(
        chat_grup_demo.clone(),
        GroupMetadata {
            chat_id: chat_grup_demo.clone(),
            name: "Grup Demo Komunitas".to_string(),
            description: "Grup utama komunitas komunitas demo — ruang diskusi Rust, egui, WebAssembly, desktop performance, arsitektur aplikasi lokal-first, dan sesi bedah kode mingguan setiap hari Sabtu pukul 20.00 WIB.".to_string(),
            community_jid: Some(comm_demo_jid.clone()),
            community_name: Some("Komunitas Demo".to_string()),
            participant_count: 148,
            is_announcement: false,
            can_add_group: true,
            is_community: false,
            my_role: "superadmin".to_string(),
            announce_only: false,
            locked: false,
            join_approval: false,
            member_add_admin_only: false,
            warning: None,
            failed_participants: Vec::new(),
            members: vec![
                GroupMember {
                    jid: "628000000000@s.whatsapp.net".to_string(),
                    name: "Anda".to_string(),
                    phone: "+62 800-0000-0000".to_string(),
                    is_admin: true,
                    is_super_admin: true,
                    error: 0,
                },
                GroupMember {
                    jid: "628000000001@s.whatsapp.net".to_string(),
                    name: "Rani".to_string(),
                    phone: "+62 800-0000-0001".to_string(),
                    is_admin: true,
                    is_super_admin: false,
                    error: 0,
                },
                GroupMember {
                    jid: "628000000002@s.whatsapp.net".to_string(),
                    name: "Andi Contoh".to_string(),
                    phone: "+62 800-0000-0002".to_string(),
                    is_admin: false,
                    is_super_admin: false,
                    error: 0,
                },
                GroupMember {
                    jid: "628000000003@s.whatsapp.net".to_string(),
                    name: "Dedi".to_string(),
                    phone: "+62 800-0000-0003".to_string(),
                    is_admin: false,
                    is_super_admin: false,
                    error: 0,
                },
                GroupMember {
                    jid: "628000000004@s.whatsapp.net".to_string(),
                    name: "Fajar Contoh".to_string(),
                    phone: "+62 800-0000-0004".to_string(),
                    is_admin: false,
                    is_super_admin: false,
                    error: 0,
                },
                GroupMember {
                    jid: "628000000005@s.whatsapp.net".to_string(),
                    name: "Maya Contoh".to_string(),
                    phone: "+62 800-0000-0005".to_string(),
                    is_admin: false,
                    is_super_admin: false,
                    error: 0,
                },
                GroupMember {
                    jid: "628000000006@s.whatsapp.net".to_string(),
                    name: "Joko Contoh".to_string(),
                    phone: "+62 800-0000-0006".to_string(),
                    is_admin: false,
                    is_super_admin: false,
                    error: 0,
                },
                GroupMember {
                    jid: "628000000007@s.whatsapp.net".to_string(),
                    name: "Lestari Contoh".to_string(),
                    phone: "+62 800-0000-0007".to_string(),
                    is_admin: false,
                    is_super_admin: false,
                    error: 0,
                },
            ],
        },
    );

    let communities = vec![CommunitySummary {
        jid: comm_demo_jid.clone(),
        name: "Komunitas Demo".to_string(),
        description: "Komunitas developer Rust & desktop UI Indonesia".to_string(),
        announcement_jid: Some(chat_dev_pinned),
        announcement_name: Some("Pengumuman Demo".to_string()),
        announcement_joined: true,
        joined_subgroups: vec![chat_grup_demo.clone(), chat_project.clone()],
        joined_subgroup_details: vec![
            GroupMetadata {
                chat_id: chat_grup_demo.clone(),
                name: "Grup Demo Komunitas".to_string(),
                community_jid: Some(comm_demo_jid.clone()),
                community_name: Some("Komunitas Demo".to_string()),
                ..Default::default()
            },
            GroupMetadata {
                chat_id: chat_project,
                name: "Pameran Proyek Demo".to_string(),
                community_jid: Some(comm_demo_jid.clone()),
                community_name: Some("Komunitas Demo".to_string()),
                ..Default::default()
            },
        ],
        error: None,
        joinable_subgroups: vec![GroupMetadata {
            chat_id: "120363000000000088@g.us".to_string(),
            name: "Demo — Lowongan & Karier".to_string(),
            description: "Info lowongan kerja remote dan kolaborasi proyek".to_string(),
            participant_count: 89,
            ..Default::default()
        }],
    }];

    DemoSnapshot {
        instances,
        accounts,
        chats,
        selected_account_id: DEMO_ACCOUNT_ID.to_string(),
        selected_chat_id: chat_grup_demo,
        messages: initial_messages,
        statuses,
        security_events,
        favorite_chats,
        muted_chats,
        chat_labels,
        group_metadata,
        communities,
        store: DemoStore {
            messages_by_chat,
            next_msg_seq: 100,
        },
    }
}

/// Applies the requested `DemoScreen` preset onto UI view state flags.
pub(crate) struct DemoScreenPreset {
    pub(crate) bootstrapping: bool,
    pub(crate) explicit_qr_mode: bool,
    pub(crate) nav_tab: NavTab,
    pub(crate) chat_filter: ChatFilter,
    pub(crate) right_drawer: RightDrawerMode,
    pub(crate) calendar: CalendarPickerState,
    pub(crate) chat_options_open: bool,
    pub(crate) chat_options_anchor: egui::Pos2,
    pub(crate) label_filter_open: bool,
    pub(crate) label_filter_anchor: egui::Pos2,
    pub(crate) active_status_idx: Option<usize>,
    pub(crate) media_hub_open: bool,
    pub(crate) media_hub_tab: MediaHubTab,
    pub(crate) show_design_sheet: bool,
    pub(crate) show_emoji_picker: bool,
    pub(crate) engine_health: EngineHealth,
}

impl DemoScreenPreset {
    pub(crate) fn for_screen(screen: DemoScreen) -> Self {
        let mut p = Self {
            bootstrapping: false,
            explicit_qr_mode: false,
            nav_tab: NavTab::Chats,
            chat_filter: ChatFilter::All,
            right_drawer: RightDrawerMode::None,
            calendar: CalendarPickerState::default(),
            chat_options_open: false,
            chat_options_anchor: egui::pos2(1410.0, 56.0),
            label_filter_open: false,
            label_filter_anchor: egui::pos2(240.0, 148.0),
            active_status_idx: None,
            media_hub_open: false,
            media_hub_tab: MediaHubTab::Media,
            show_design_sheet: false,
            show_emoji_picker: false,
            engine_health: EngineHealth::Healthy,
        };
        match screen {
            DemoScreen::Login => {
                p.explicit_qr_mode = true;
            }
            DemoScreen::FilterGrup => {
                p.chat_filter = ChatFilter::Groups;
            }
            DemoScreen::Chat => {}
            DemoScreen::InfoGrup => {
                p.right_drawer = RightDrawerMode::GroupInfo;
            }
            DemoScreen::Loading => {
                p.bootstrapping = true;
            }
            DemoScreen::Komunitas => {
                p.nav_tab = NavTab::Communities;
            }
            DemoScreen::Diarsipkan => {
                p.nav_tab = NavTab::Archived;
            }
            DemoScreen::Status => {
                p.nav_tab = NavTab::Status;
            }
            DemoScreen::StatusViewer => {
                p.nav_tab = NavTab::Status;
                p.active_status_idx = Some(0);
            }
            DemoScreen::CariPesan => {
                p.right_drawer = RightDrawerMode::SearchMessages;
            }
            DemoScreen::Kalender => {
                p.right_drawer = RightDrawerMode::SearchMessages;
                p.calendar.open = true;
            }
            DemoScreen::MenuOpsi => {
                p.chat_options_open = true;
            }
            DemoScreen::FilterLabel => {
                p.label_filter_open = true;
            }
            DemoScreen::MediaHubMedia => {
                p.media_hub_open = true;
                p.media_hub_tab = MediaHubTab::Media;
            }
            DemoScreen::MediaHubDokumen => {
                p.media_hub_open = true;
                p.media_hub_tab = MediaHubTab::Documents;
            }
            DemoScreen::MediaHubTautan => {
                p.media_hub_open = true;
                p.media_hub_tab = MediaHubTab::Links;
            }
            DemoScreen::Settings => {
                p.nav_tab = NavTab::Settings;
            }
            DemoScreen::IconSheet => {
                p.show_design_sheet = true;
            }
            DemoScreen::MediaPreview => {}
            DemoScreen::StatusBanner => {
                p.engine_health = EngineHealth::Reconnecting {
                    attempt: 2,
                    next_in_s: 5,
                };
            }
            DemoScreen::Emoji => {
                p.show_emoji_picker = true;
            }
            DemoScreen::Channels => {
                p.nav_tab = NavTab::Channels;
            }
        }
        p
    }
}

/// Generates `count` synthetic chats for virtualization stress tests (Gerbang F4: 5,000 chats at 60 fps).
#[allow(dead_code)]
pub(crate) fn generate_bulk_demo_chats(count: usize) -> Vec<Chat> {
    let now_ts = Local::now().timestamp();
    (0..count)
        .map(|i| Chat {
            account_id: DEMO_ACCOUNT_ID.to_string(),
            chat_id: format!("628000000{:04}@s.whatsapp.net", i % 10_000),
            name: format!("Kontak Uji #{i:04}"),
            unread_count: if i % 7 == 0 { (i % 5) as i64 + 1 } else { 0 },
            last_message_ts: Some(now_ts - (i as i64 * 60)),
            last_message_preview: Some(format!("Pesan uji sintetis ke-{i} untuk uji scroll 60fps")),
            is_pinned: i < 2,
            ..Default::default()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_snapshot_populates_all_collections() {
        let snap = build_demo_snapshot();
        assert_eq!(snap.accounts.len(), 1);
        assert_eq!(snap.accounts[0].status, "WORKING");
        assert!(snap.chats.len() >= 10);
        assert!(snap.chats.iter().any(|c| c.is_archived));
        assert!(snap.chats.iter().any(|c| c.is_pinned));
        assert!(snap.chats.iter().any(|c| c.is_channel));
        assert!(snap.chats.iter().any(|c| c.chat_id.ends_with("@g.us")));
        assert!(!snap.messages.is_empty());
        assert!(snap.messages.iter().any(|m| m.quoted_body.is_some()));
        assert!(snap
            .store
            .messages_by_chat
            .values()
            .flatten()
            .any(|m| m.reaction.is_some()));
        assert!(snap
            .store
            .messages_by_chat
            .values()
            .flatten()
            .any(|m| m.msg_type == "document"));
        assert!(snap
            .store
            .messages_by_chat
            .values()
            .flatten()
            .any(|m| m.body.contains("https://")));
        assert!(snap.statuses.len() >= 2);
        assert!(!snap.security_events.is_empty());
    }

    #[test]
    fn demo_phone_numbers_are_synthetic() {
        let snap = build_demo_snapshot();
        for acc in &snap.accounts {
            if let Some(ref jid) = acc.me_id {
                assert!(
                    jid.starts_with("6280000000"),
                    "Account JID must be synthetic: {jid}"
                );
            }
        }
        for chat in &snap.chats {
            if chat.chat_id.ends_with("@s.whatsapp.net") {
                assert!(
                    chat.chat_id.starts_with("6280000000"),
                    "Personal chat JID must be synthetic: {}",
                    chat.chat_id
                );
            } else if chat.chat_id.ends_with("@g.us") || chat.chat_id.ends_with("@newsletter") {
                assert!(
                    chat.chat_id.starts_with("1203630000000000"),
                    "Group/channel JID must be synthetic: {}",
                    chat.chat_id
                );
            }
        }
        for msg in snap.store.messages_by_chat.values().flatten() {
            if let Some(ref phone) = msg.sender_phone {
                assert!(
                    phone.starts_with("+62 800-0000-"),
                    "Sender phone must be synthetic: {phone}"
                );
            }
            if let Some(ref sjid) = msg.sender_jid {
                assert!(
                    sjid.starts_with("6280000000"),
                    "Sender JID must be synthetic: {sjid}"
                );
            }
        }
        for st in &snap.statuses {
            assert!(
                st.sender_jid.starts_with("6280000000"),
                "Status sender JID must be synthetic: {}",
                st.sender_jid
            );
        }
    }

    #[test]
    fn demo_store_local_send_react_and_search() {
        let mut snap = build_demo_snapshot();
        let chat_id = snap.selected_chat_id.clone();
        let before_len = snap.store.messages_for(&chat_id).len();

        let sent =
            snap.store
                .append_outbound(DEMO_ACCOUNT_ID, &chat_id, "Halo uji demo F0-05", None);
        assert_eq!(sent.direction, MessageDirection::Outbound);
        assert_eq!(snap.store.messages_for(&chat_id).len(), before_len + 1);

        snap.store.react_message(&chat_id, &sent.message_id, "👍");
        let after = snap.store.messages_for(&chat_id);
        let found = after
            .iter()
            .find(|m| m.message_id == sent.message_id)
            .expect("sent demo message must exist");
        assert_eq!(found.reaction.as_deref(), Some("👍"));

        let hits = snap.store.search_messages("uji demo F0-05");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].message_id, sent.message_id);
    }

    #[test]
    fn parse_demo_cli_and_env_flags() {
        let base = vec!["wahadesk.exe".to_string()];
        assert_eq!(parse_demo_config(&base, None, None, None, None), None);
        assert_eq!(parse_demo_config(&base, Some("0"), None, None, None), None);
        assert_eq!(
            parse_demo_config(&base, Some("1"), Some("kalender"), None, None),
            Some(DemoConfig::new(DemoScreen::Kalender))
        );

        let args = vec![
            "wahadesk.exe".to_string(),
            "--demo".to_string(),
            "--demo-screen".to_string(),
            "14_media_hub_media".to_string(),
        ];
        assert_eq!(
            parse_demo_config(&args, None, None, None, None),
            Some(DemoConfig::new(DemoScreen::MediaHubMedia))
        );

        let eq_args = vec![
            "wahadesk.exe".to_string(),
            "--demo-screen=login".to_string(),
        ];
        assert_eq!(
            parse_demo_config(&eq_args, None, None, None, None),
            Some(DemoConfig::new(DemoScreen::Login))
        );
    }

    #[test]
    fn parse_screenshot_and_window_only_with_demo() {
        // Tanpa demo: screenshot/window diabaikan.
        let no_demo = vec![
            "wahadesk.exe".to_string(),
            "--screenshot=out.png".to_string(),
            "--window=1440x900".to_string(),
        ];
        assert_eq!(parse_demo_config(&no_demo, None, None, None, None), None);
        assert_eq!(
            parse_demo_config(&no_demo, None, None, Some("env.png"), Some("1440x900")),
            None
        );

        let args = vec![
            "wahadesk.exe".to_string(),
            "--demo-screen=03_chat_grup_demo".to_string(),
            "--screenshot".to_string(),
            "shots/03.png".to_string(),
            "--window=1440x900".to_string(),
        ];
        let cfg = parse_demo_config(&args, None, None, Some("env.png"), Some("800x600"))
            .expect("demo config");
        assert_eq!(cfg.screen, DemoScreen::Chat);
        assert_eq!(cfg.screenshot, Some(PathBuf::from("shots/03.png")));
        assert_eq!(cfg.window, Some((1440, 900)));

        // Env saja (bersama env demo) juga berlaku.
        let cfg = parse_demo_config(
            &base_args(),
            Some("1"),
            None,
            Some("env.png"),
            Some("1440X900"),
        )
        .expect("demo config dari env");
        assert_eq!(cfg.screenshot, Some(PathBuf::from("env.png")));
        assert_eq!(cfg.window, Some((1440, 900)));

        assert_eq!(parse_window_size("1440x900"), Some((1440, 900)));
        assert_eq!(parse_window_size("0x900"), None);
        assert_eq!(parse_window_size("1440"), None);
        assert_eq!(parse_window_size("abc"), None);
    }

    fn base_args() -> Vec<String> {
        vec!["wahadesk.exe".to_string()]
    }

    #[test]
    fn demo_screen_03_matches_figcraft_golden_data() {
        use chrono::Timelike;
        let snap = build_demo_snapshot();
        let visible_names: Vec<&str> = snap
            .chats
            .iter()
            .filter(|c| !c.is_archived && !c.is_channel)
            .take(9)
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(
            visible_names,
            vec![
                "Grup Pengembang Demo",
                "@pengguna_demo (Anda)",
                "Grup Demo Komunitas",
                "Pameran Proyek Demo",
                "Komunitas Kafe Demo",
                "Grup Demo Komunitas #2",
                "#KomunitasKota Demo",
                "Ruang Kerja Demo",
                "Kelompok Belajar Demo",
            ]
        );
        let selected = snap
            .chats
            .iter()
            .find(|c| c.chat_id == snap.selected_chat_id)
            .expect("chat terpilih");
        assert_eq!(selected.name, "Grup Demo Komunitas");
        assert_eq!(selected.unread_count, 1);
        assert!(selected.community_jid.is_some());

        assert_eq!(snap.messages.len(), 3);
        let senders: Vec<Option<&str>> = snap
            .messages
            .iter()
            .map(|m| m.sender_name.as_deref())
            .collect();
        assert_eq!(senders, vec![Some("Andi Contoh"), Some("Rani"), Some("Dedi")]);
        let times: Vec<(u32, u32)> = snap
            .messages
            .iter()
            .map(|m| {
                let dt = Local
                    .timestamp_opt(m.timestamp, 0)
                    .single()
                    .expect("timestamp valid");
                (dt.hour(), dt.minute())
            })
            .collect();
        assert_eq!(times, vec![(19, 52), (19, 55), (19, 57)]);
        assert!(snap.messages[0].body.contains("strip symbols"));
        assert_eq!(snap.messages[0].quoted_sender.as_deref(), Some("~ Gi"));
        assert!(snap.messages[2].body.contains("wajib bikin issue"));
        assert_eq!(
            snap.messages[2].quoted_sender.as_deref(),
            Some("~ Andi Contoh")
        );
    }
}
