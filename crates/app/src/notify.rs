//! Notifikasi desktop (toast Windows) untuk pesan masuk.
//!
//! Keputusan tampil/tidak adalah fungsi murni ([`decide`]) agar bisa
//! diuji tanpa memunculkan toast sungguhan: menghormati setting
//! on/off, pratinjau isi, mute per chat, chat terkunci PIN / aplikasi
//! terkunci (tanpa nama/isi sensitif), dan hanya saat jendela tidak
//! fokus (termasuk minimize). Worker yang memanggilnya — bukan UI —
//! karena frame egui berhenti saat jendela diminimize, sedangkan
//! event WebSocket tetap berjalan di worker.
//!
//! Toast memakai WinRT `ToastNotificationManager` dengan AppUserModelID
//! sendiri yang didaftarkan di registry HKCU (jalur resmi aplikasi
//! unpackaged), bukan AUMID PowerShell. Klik toast mengirim
//! (account_id, chat_id) lewat channel ke UI untuk membuka chat.

use std::collections::{HashSet, VecDeque};
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex};

/// AppUserModelID WahaDesk untuk toast Windows.
pub const APP_USER_MODEL_ID: &str = "io.wahadesk.WahaDesk";
/// Pesan lebih tua dari ini dianggap riwayat/sinkronisasi, bukan live.
pub const MAX_NOTIFY_AGE_SECS: i64 = 300;

/// Keadaan UI yang dibutuhkan worker untuk memutuskan notifikasi.
/// Diperbarui UI setiap frame; dibaca worker saat pesan masuk.
#[derive(Debug, Clone)]
pub struct NotifyShared {
    pub enabled: bool,
    pub hide_preview: bool,
    pub window_focused: bool,
    pub app_locked: bool,
    pub selected_account_id: Option<String>,
    pub selected_chat_id: Option<String>,
    /// Mute lokal (selain `muted_until` di storage).
    pub muted_chats: HashSet<String>,
    /// Chat terkunci PIN yang sudah dibuka pada sesi ini.
    pub unlocked_chats: HashSet<String>,
}

impl Default for NotifyShared {
    fn default() -> Self {
        Self {
            enabled: true,
            hide_preview: false,
            // Anggap fokus sampai UI melaporkan sebaliknya, agar tidak
            // ada toast sebelum frame pertama / setting termuat.
            window_focused: true,
            app_locked: false,
            selected_account_id: None,
            selected_chat_id: None,
            muted_chats: HashSet::new(),
            unlocked_chats: HashSet::new(),
        }
    }
}

pub type SharedNotifyState = Arc<Mutex<NotifyShared>>;

pub fn new_shared_notify_state() -> SharedNotifyState {
    Arc::new(Mutex::new(NotifyShared::default()))
}

/// Isi toast yang siap ditampilkan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastContent {
    pub title: String,
    pub body: String,
    pub account_id: String,
    pub chat_id: String,
}

/// Masukan keputusan notifikasi untuk satu pesan masuk.
pub struct IncomingNotifyInput<'a> {
    pub account_id: &'a str,
    pub chat_id: &'a str,
    pub chat_name: Option<&'a str>,
    pub sender_name: Option<&'a str>,
    pub body: &'a str,
    pub msg_type: &'a str,
    pub is_inbound: bool,
    pub muted_until: Option<i64>,
    pub chat_is_locked: bool,
    pub message_ts: i64,
    pub now_ts: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotifyDecision {
    Show(ToastContent),
    /// Alasan lewati (untuk log/debug, bukan ditampilkan ke pengguna).
    Skip(&'static str),
}

fn is_muted_at(muted_until: Option<i64>, now_ts: i64) -> bool {
    match muted_until {
        Some(ts) if ts < 0 => true,
        Some(ts) => ts > now_ts,
        None => false,
    }
}

fn clean_text(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut last_space = false;
    for ch in raw.chars() {
        let ch = if ch.is_control() { ' ' } else { ch };
        if ch == ' ' {
            if last_space {
                continue;
            }
            last_space = true;
        } else {
            last_space = false;
        }
        out.push(ch);
        if out.chars().count() >= max_chars {
            break;
        }
    }
    let trimmed = out.trim().to_string();
    if raw.trim().chars().count() > max_chars && !trimmed.is_empty() {
        format!("{trimmed}…")
    } else {
        trimmed
    }
}

fn generic_body(msg_type: &str, is_group: bool) -> String {
    let label = match msg_type {
        "audio" | "voice" => "Voice note baru",
        "image" => "Foto baru",
        "video" | "gif" => "Video baru",
        "sticker" => "Stiker baru",
        "document" => "Dokumen baru",
        "location" => "Lokasi baru",
        _ => "Pesan baru",
    };
    if is_group {
        format!("{label} di grup ini")
    } else {
        label.to_string()
    }
}

/// Keputusan murni: tampilkan toast atau lewati, beserta isinya.
/// Privasi: aplikasi terkunci / chat terkunci PIN yang belum dibuka
/// menghasilkan toast generik tanpa nama maupun isi pesan.
pub fn decide(shared: &NotifyShared, input: &IncomingNotifyInput) -> NotifyDecision {
    if !shared.enabled {
        return NotifyDecision::Skip("notifikasi desktop nonaktif");
    }
    if !input.is_inbound {
        return NotifyDecision::Skip("pesan keluar");
    }
    if input.chat_id == "status@broadcast" || input.chat_id.ends_with("@broadcast") {
        return NotifyDecision::Skip("status/broadcast");
    }
    if (input.now_ts - input.message_ts).abs() > MAX_NOTIFY_AGE_SECS {
        return NotifyDecision::Skip("pesan lama/riwayat");
    }
    if shared.window_focused {
        return NotifyDecision::Skip("jendela fokus");
    }
    if is_muted_at(input.muted_until, input.now_ts) || shared.muted_chats.contains(input.chat_id) {
        return NotifyDecision::Skip("chat disenyapkan");
    }

    let chat_locked = input.chat_is_locked && !shared.unlocked_chats.contains(input.chat_id);
    if shared.app_locked || chat_locked {
        return NotifyDecision::Show(ToastContent {
            title: "WahaDesk".to_string(),
            body: "Anda menerima pesan baru.".to_string(),
            account_id: input.account_id.to_string(),
            chat_id: input.chat_id.to_string(),
        });
    }

    let is_group = input.chat_id.ends_with("@g.us");
    let chat_name = input
        .chat_name
        .map(str::trim)
        .filter(|n| !n.is_empty() && *n != input.chat_id);
    let sender_name = input.sender_name.map(str::trim).filter(|n| !n.is_empty());
    let title = if is_group {
        chat_name.unwrap_or("Grup").to_string()
    } else {
        chat_name
            .or(sender_name)
            .unwrap_or("Pesan baru")
            .to_string()
    };
    let body = if shared.hide_preview {
        generic_body(input.msg_type, is_group)
    } else {
        let text = clean_text(input.body, 180);
        let text = if text.is_empty() {
            generic_body(input.msg_type, false)
        } else {
            text
        };
        if is_group {
            format!("{}: {}", sender_name.unwrap_or("Anggota grup"), text)
        } else {
            text
        }
    };
    NotifyDecision::Show(ToastContent {
        title: clean_text(&title, 80),
        body,
        account_id: input.account_id.to_string(),
        chat_id: input.chat_id.to_string(),
    })
}

fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Argumen aktivasi toast: `open-chat|<account_id>|<chat_id>`.
/// Toast uji memakai argumen `test` (klik hanya memfokuskan jendela).
pub fn activation_arg(account_id: &str, chat_id: &str) -> String {
    if chat_id.is_empty() {
        "test".to_string()
    } else {
        format!("open-chat|{account_id}|{chat_id}")
    }
}

pub fn parse_activation_arg(arg: &str) -> Option<(String, String)> {
    let rest = arg.strip_prefix("open-chat|")?;
    let (account_id, chat_id) = rest.split_once('|')?;
    if account_id.is_empty() || chat_id.is_empty() {
        return None;
    }
    Some((account_id.to_string(), chat_id.to_string()))
}

/// XML toast WinRT (template ToastGeneric dua baris teks).
pub fn toast_xml(content: &ToastContent) -> String {
    format!(
        "<toast launch=\"{}\" activationType=\"foreground\">\
         <visual><binding template=\"ToastGeneric\">\
         <text>{}</text><text>{}</text>\
         </binding></visual></toast>",
        xml_escape(&activation_arg(&content.account_id, &content.chat_id)),
        xml_escape(&content.title),
        xml_escape(&content.body),
    )
}

/// Klik toast yang diteruskan ke UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotifyClick {
    OpenChat { account_id: String, chat_id: String },
    FocusOnly,
}

/// Penampil toast milik worker: dedupe pesan, simpan toast terakhir
/// agar handler klik tetap hidup, dan laporkan kegagalan sekali saja
/// sampai berhasil lagi (degradasi jujur, bukan senyap / bukan spam).
pub struct DesktopNotifier {
    click_tx: std_mpsc::Sender<NotifyClick>,
    seen: HashSet<String>,
    seen_order: VecDeque<String>,
    failure_reported: bool,
    #[cfg(windows)]
    kept_toasts: Vec<windows::UI::Notifications::ToastNotification>,
}

impl DesktopNotifier {
    pub fn new(click_tx: std_mpsc::Sender<NotifyClick>) -> Self {
        Self {
            click_tx,
            seen: HashSet::new(),
            seen_order: VecDeque::new(),
            failure_reported: false,
            #[cfg(windows)]
            kept_toasts: Vec::new(),
        }
    }

    /// `true` bila pesan ini belum pernah dinotifikasi (dedupe terbatas).
    pub fn mark_seen(&mut self, account_id: &str, message_id: &str) -> bool {
        let key = format!("{account_id}|{message_id}");
        if !self.seen.insert(key.clone()) {
            return false;
        }
        self.seen_order.push_back(key);
        while self.seen_order.len() > 256 {
            if let Some(old) = self.seen_order.pop_front() {
                self.seen.remove(&old);
            }
        }
        true
    }

    /// Tampilkan toast. `on_wake` dipanggil saat toast diklik agar UI
    /// bangun (request_repaint) walau jendela diminimize.
    pub fn show(
        &mut self,
        content: &ToastContent,
        on_wake: &Arc<dyn Fn() + Send + Sync>,
    ) -> Result<(), String> {
        let result = self.show_inner(content, on_wake);
        match &result {
            Ok(()) => self.failure_reported = false,
            Err(e) => {
                tracing::warn!(error = %e, "Toast notifikasi desktop gagal ditampilkan");
            }
        }
        result
    }

    /// Kegagalan perlu dilaporkan ke UI hanya sekali sampai pulih.
    pub fn take_failure_report(&mut self) -> bool {
        if self.failure_reported {
            false
        } else {
            self.failure_reported = true;
            true
        }
    }

    #[cfg(windows)]
    fn show_inner(
        &mut self,
        content: &ToastContent,
        on_wake: &Arc<dyn Fn() + Send + Sync>,
    ) -> Result<(), String> {
        use windows::core::{IInspectable, Interface, HSTRING};
        use windows::Data::Xml::Dom::XmlDocument;
        use windows::Foundation::TypedEventHandler;
        use windows::UI::Notifications::{
            ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
        };

        ensure_aumid_registered()?;
        let doc = XmlDocument::new().map_err(|e| format!("XmlDocument gagal: {e}"))?;
        doc.LoadXml(&HSTRING::from(toast_xml(content)))
            .map_err(|e| format!("XML toast tidak valid: {e}"))?;
        let toast = ToastNotification::CreateToastNotification(&doc)
            .map_err(|e| format!("ToastNotification gagal dibuat: {e}"))?;
        // Tag per chat: toast baru dari chat sama menggantikan yang lama
        // di Action Center alih-alih menumpuk.
        let tag: String = content.chat_id.chars().take(64).collect();
        if !tag.is_empty() {
            let _ = toast.SetTag(&HSTRING::from(tag));
            let _ = toast.SetGroup(&HSTRING::from("wahadesk"));
        }
        let click_tx = self.click_tx.clone();
        let wake = on_wake.clone();
        let handler =
            TypedEventHandler::<ToastNotification, IInspectable>::new(move |_sender, args| {
                let arg = args
                    .as_ref()
                    .and_then(|a| a.cast::<ToastActivatedEventArgs>().ok())
                    .and_then(|a| a.Arguments().ok())
                    .map(|h| h.to_string())
                    .unwrap_or_default();
                let click = match parse_activation_arg(&arg) {
                    Some((account_id, chat_id)) => NotifyClick::OpenChat {
                        account_id,
                        chat_id,
                    },
                    None => NotifyClick::FocusOnly,
                };
                let _ = click_tx.send(click);
                wake();
                Ok(())
            });
        toast
            .Activated(&handler)
            .map_err(|e| format!("Handler klik toast gagal dipasang: {e}"))?;
        let notifier =
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_USER_MODEL_ID))
                .map_err(|e| format!("ToastNotifier gagal dibuat: {e}"))?;
        notifier
            .Show(&toast)
            .map_err(|e| format!("Toast gagal ditampilkan: {e}"))?;
        self.kept_toasts.push(toast);
        if self.kept_toasts.len() > 8 {
            self.kept_toasts.remove(0);
        }
        Ok(())
    }

    #[cfg(not(windows))]
    fn show_inner(
        &mut self,
        _content: &ToastContent,
        _on_wake: &Arc<dyn Fn() + Send + Sync>,
    ) -> Result<(), String> {
        Err("Notifikasi desktop hanya tersedia di Windows.".into())
    }
}

/// Set AUMID proses (dipanggil sekali di awal `main`, Windows saja).
pub fn set_process_aumid() {
    #[cfg(windows)]
    {
        use windows::core::HSTRING;
        use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
        let _ =
            unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(APP_USER_MODEL_ID)) };
    }
}

/// Daftarkan AUMID di HKCU agar toast aplikasi unpackaged tampil
/// dengan nama WahaDesk (bukan nama proses lain). Idempoten.
#[cfg(windows)]
fn ensure_aumid_registered() -> Result<(), String> {
    use std::sync::OnceLock;
    static DONE: OnceLock<Result<(), String>> = OnceLock::new();
    DONE.get_or_init(register_aumid).clone()
}

#[cfg(windows)]
fn register_aumid() -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE,
        REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    let subkey = format!("Software\\Classes\\AppUserModelId\\{APP_USER_MODEL_ID}");
    let mut key = HKEY::default();
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            &HSTRING::from(subkey.as_str()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        )
    };
    if status.is_err() {
        return Err(format!(
            "Registrasi AppUserModelID gagal (kode {})",
            status.0
        ));
    }
    let display_name: Vec<u16> = "WahaDesk\0".encode_utf16().collect();
    let bytes: &[u8] = unsafe {
        std::slice::from_raw_parts(display_name.as_ptr() as *const u8, display_name.len() * 2)
    };
    let set_status =
        unsafe { RegSetValueExW(key, &HSTRING::from("DisplayName"), 0, REG_SZ, Some(bytes)) };
    let _ = unsafe { RegCloseKey(key) };
    if set_status.is_err() {
        return Err(format!(
            "Menulis DisplayName notifikasi gagal (kode {})",
            set_status.0
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared_unfocused() -> NotifyShared {
        NotifyShared {
            window_focused: false,
            ..NotifyShared::default()
        }
    }

    fn input<'a>(chat_id: &'a str, body: &'a str) -> IncomingNotifyInput<'a> {
        IncomingNotifyInput {
            account_id: "akun-1",
            chat_id,
            chat_name: Some("Budi"),
            sender_name: Some("Budi"),
            body,
            msg_type: "text",
            is_inbound: true,
            muted_until: None,
            chat_is_locked: false,
            message_ts: 1_000,
            now_ts: 1_010,
        }
    }

    fn shown(decision: NotifyDecision) -> ToastContent {
        match decision {
            NotifyDecision::Show(c) => c,
            NotifyDecision::Skip(r) => panic!("harusnya tampil, dilewati: {r}"),
        }
    }

    #[test]
    fn dm_tidak_fokus_tampil_dengan_nama_dan_isi() {
        let c = shown(decide(
            &shared_unfocused(),
            &input("6281200000000@s.whatsapp.net", "Halo, jadi berangkat?"),
        ));
        assert_eq!(c.title, "Budi");
        assert_eq!(c.body, "Halo, jadi berangkat?");
    }

    #[test]
    fn fokus_nonaktif_keluar_dan_lama_dilewati() {
        let mut s = shared_unfocused();
        s.window_focused = true;
        assert!(matches!(
            decide(&s, &input("1@s.whatsapp.net", "x")),
            NotifyDecision::Skip(_)
        ));
        s.window_focused = false;
        s.enabled = false;
        assert!(matches!(
            decide(&s, &input("1@s.whatsapp.net", "x")),
            NotifyDecision::Skip(_)
        ));
        s.enabled = true;
        let mut keluar = input("1@s.whatsapp.net", "x");
        keluar.is_inbound = false;
        assert!(matches!(decide(&s, &keluar), NotifyDecision::Skip(_)));
        let mut lama = input("1@s.whatsapp.net", "x");
        lama.message_ts = 1_010 - MAX_NOTIFY_AGE_SECS - 1;
        assert!(matches!(decide(&s, &lama), NotifyDecision::Skip(_)));
        assert!(matches!(
            decide(&s, &input("status@broadcast", "x")),
            NotifyDecision::Skip(_)
        ));
    }

    #[test]
    fn mute_storage_dan_lokal_dihormati() {
        let s = shared_unfocused();
        let mut muted = input("1@s.whatsapp.net", "x");
        muted.muted_until = Some(-1);
        assert!(matches!(decide(&s, &muted), NotifyDecision::Skip(_)));
        muted.muted_until = Some(2_000);
        assert!(matches!(decide(&s, &muted), NotifyDecision::Skip(_)));
        muted.muted_until = Some(500);
        assert!(matches!(decide(&s, &muted), NotifyDecision::Show(_)));
        let mut s2 = shared_unfocused();
        s2.muted_chats.insert("1@s.whatsapp.net".into());
        assert!(matches!(
            decide(&s2, &input("1@s.whatsapp.net", "x")),
            NotifyDecision::Skip(_)
        ));
    }

    #[test]
    fn pin_dan_kunci_aplikasi_tanpa_nama_atau_isi() {
        let s = shared_unfocused();
        let mut terkunci = input("1@s.whatsapp.net", "isi rahasia");
        terkunci.chat_is_locked = true;
        let c = shown(decide(&s, &terkunci));
        assert_eq!(c.title, "WahaDesk");
        assert!(!c.body.contains("rahasia") && !c.body.contains("Budi"));
        let mut s2 = shared_unfocused();
        s2.unlocked_chats.insert("1@s.whatsapp.net".into());
        assert_eq!(shown(decide(&s2, &terkunci)).title, "Budi");
        let mut s3 = shared_unfocused();
        s3.app_locked = true;
        let c3 = shown(decide(&s3, &input("1@s.whatsapp.net", "isi rahasia")));
        assert_eq!(c3.title, "WahaDesk");
        assert!(!c3.body.contains("rahasia"));
    }

    #[test]
    fn grup_menampilkan_nama_grup_dan_pengirim() {
        let s = shared_unfocused();
        let mut grup = input("120363000000000001@g.us", "Rapat jam 9");
        grup.chat_name = Some("Tim Proyek");
        grup.sender_name = Some("Sari");
        let c = shown(decide(&s, &grup));
        assert_eq!(c.title, "Tim Proyek");
        assert_eq!(c.body, "Sari: Rapat jam 9");
    }

    #[test]
    fn sembunyikan_pratinjau_tanpa_isi() {
        let mut s = shared_unfocused();
        s.hide_preview = true;
        let c = shown(decide(&s, &input("1@s.whatsapp.net", "isi rahasia")));
        assert_eq!(c.title, "Budi");
        assert_eq!(c.body, "Pesan baru");
        let mut vn = input("1@s.whatsapp.net", "[Voice Note]");
        vn.msg_type = "audio";
        assert_eq!(shown(decide(&s, &vn)).body, "Voice note baru");
    }

    #[test]
    fn xml_dan_argumen_aktivasi_aman() {
        let content = ToastContent {
            title: "A & B <grup>".into(),
            body: "kata \"penting\"".into(),
            account_id: "inst:default".into(),
            chat_id: "120363@g.us".into(),
        };
        let xml = toast_xml(&content);
        assert!(xml.contains("A &amp; B &lt;grup&gt;"));
        assert!(xml.contains("&quot;penting&quot;"));
        assert_eq!(
            parse_activation_arg(&activation_arg("inst:default", "120363@g.us")),
            Some(("inst:default".into(), "120363@g.us".into()))
        );
        assert_eq!(parse_activation_arg("test"), None);
    }

    #[test]
    fn dedupe_pesan_terbatas() {
        let (tx, _rx) = std_mpsc::channel();
        let mut n = DesktopNotifier::new(tx);
        assert!(n.mark_seen("a", "m1"));
        assert!(!n.mark_seen("a", "m1"));
        assert!(n.mark_seen("a", "m2"));
        assert!(n.take_failure_report());
        assert!(!n.take_failure_report());
    }
}
