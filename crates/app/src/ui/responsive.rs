//! Responsif, aksesibilitas, dan preferensi gerak (kelompok 5 polish UI).
//!
//! Satu tempat untuk keputusan murni yang bisa diuji tanpa konteks egui:
//! - breakpoint layout (drawer overlay < 1200, sidebar menyusut < 1000,
//!   satu panel < 900),
//! - preferensi gerak tri-state (Ikuti sistem / Kurangi / Penuh) yang
//!   digabung dengan override env `WAHADESK_REDUCED_MOTION` dan pengaturan
//!   animasi Windows (`SPI_GETCLIENTAREAANIMATION`),
//! - zoom UI (Ctrl +/-/0) dan jendela render pesan,
//! - helper AccessKit (`widget_info`) + ring fokus eksplisit untuk widget
//!   gambar-sendiri (tombol ikon, rail, baris chat, bubble, chip).
//!
//! Pada lebar golden 1440 semua nilai sama dengan token FigCraft lama
//! (rail 64 + sidebar 412 + drawer 412 inline), jadi screenshot golden
//! tidak berubah.

use eframe::egui;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::theme::{ACCENT_GREEN, NAV_RAIL_W, RIGHT_DRAWER_W, SIDEBAR_W};

/// Di bawah lebar ini drawer kanan menjadi overlay di atas percakapan,
/// bukan kolom yang menggeser kanvas (900 - 64 - 412 - 412 = 12 px!).
pub const BP_DRAWER_OVERLAY: f32 = 1200.0;
/// Di bawah lebar ini sidebar menyusut dari 412 menuju 320.
pub const BP_SIDEBAR_SHRINK: f32 = 1000.0;
/// Di bawah lebar ini mode satu panel: daftar <-> percakapan + kembali.
pub const BP_SINGLE_PANEL: f32 = 900.0;
/// Lebar sidebar minimum saat menyusut (di luar mode satu panel).
pub const SIDEBAR_MIN_W: f32 = 320.0;
/// Ukuran jendela minimum baru (mode satu panel tetap nyaman).
pub const WINDOW_MIN_W: f32 = 720.0;
pub const WINDOW_MIN_H: f32 = 520.0;

/// Rencana layout untuk satu lebar jendela (poin logis, sesudah zoom).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutPlan {
    /// Lebar kolom 2 untuk tab non-chat (status/panggilan/asisten).
    pub sidebar_w: f32,
    /// Lebar kolom 2 daftar chat; memenuhi sisa jendela di mode satu panel.
    pub chat_sidebar_w: f32,
    /// Lebar drawer kanan saat terbuka penuh.
    pub drawer_w: f32,
    /// Drawer melayang di atas percakapan (dengan scrim), bukan kolom.
    pub drawer_overlay: bool,
    /// Hanya satu dari daftar/percakapan yang tampil.
    pub single_panel: bool,
}

/// Keputusan breakpoint murni dari lebar jendela.
pub fn layout_plan(window_w: f32) -> LayoutPlan {
    let w = window_w.max(0.0);
    let single_panel = w < BP_SINGLE_PANEL;
    // 1000 -> 412, 900 -> 320, linear di antaranya; di bawah 900 tetap
    // 320 untuk tab non-chat agar panel tengahnya tidak terjepit habis.
    let sidebar_w = if w >= BP_SIDEBAR_SHRINK {
        SIDEBAR_W
    } else {
        (w - 580.0).clamp(SIDEBAR_MIN_W, SIDEBAR_W)
    };
    let chat_sidebar_w = if single_panel {
        (w - NAV_RAIL_W).max(SIDEBAR_MIN_W)
    } else {
        sidebar_w
    };
    LayoutPlan {
        sidebar_w,
        chat_sidebar_w,
        drawer_w: RIGHT_DRAWER_W.min((w - NAV_RAIL_W).max(280.0)),
        drawer_overlay: w < BP_DRAWER_OVERLAY,
        single_panel,
    }
}

/// Rencana layout untuk frame ini.
pub fn current_layout(ctx: &egui::Context) -> LayoutPlan {
    layout_plan(ctx.screen_rect().width())
}

/// Lebar sidebar tab non-chat frame ini.
pub fn sidebar_width(ctx: &egui::Context) -> f32 {
    current_layout(ctx).sidebar_w
}

/// Lebar sidebar daftar chat (termasuk arsip/komunitas) frame ini.
pub fn chat_sidebar_width(ctx: &egui::Context) -> f32 {
    current_layout(ctx).chat_sidebar_w
}

// ---------------------------------------------------------------- gerak

/// Preferensi gerak pengguna (Setelan > Chats > Gerak & aksesibilitas).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MotionPreference {
    /// Ikuti pengaturan animasi sistem operasi.
    #[default]
    System,
    /// Selalu kurangi gerak (transisi seketika, indikator statis).
    Reduced,
    /// Selalu animasi penuh, abaikan pengaturan sistem.
    Full,
}

impl MotionPreference {
    pub fn as_setting(self) -> &'static str {
        match self {
            MotionPreference::System => "system",
            MotionPreference::Reduced => "reduced",
            MotionPreference::Full => "full",
        }
    }

    pub fn from_setting(s: &str) -> Option<Self> {
        match s {
            "system" => Some(MotionPreference::System),
            "reduced" => Some(MotionPreference::Reduced),
            "full" => Some(MotionPreference::Full),
            _ => None,
        }
    }

    fn as_u8(self) -> u8 {
        match self {
            MotionPreference::System => 0,
            MotionPreference::Reduced => 1,
            MotionPreference::Full => 2,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => MotionPreference::Reduced,
            2 => MotionPreference::Full,
            _ => MotionPreference::System,
        }
    }
}

/// Keputusan reduced-motion murni: override env (bila diset) menang atas
/// preferensi pengguna; preferensi Sistem mengikuti OS.
pub fn resolve_reduced_motion(
    pref: MotionPreference,
    os_reduced: bool,
    env_override: Option<bool>,
) -> bool {
    if let Some(v) = env_override {
        return v;
    }
    match pref {
        MotionPreference::System => os_reduced,
        MotionPreference::Reduced => true,
        MotionPreference::Full => false,
    }
}

static MOTION_PREF: AtomicU8 = AtomicU8::new(0);

/// Terapkan preferensi dari setelan (dipanggil saat muat & saat diubah).
pub fn set_motion_preference(pref: MotionPreference) {
    MOTION_PREF.store(pref.as_u8(), Ordering::Relaxed);
}

pub fn motion_preference() -> MotionPreference {
    MotionPreference::from_u8(MOTION_PREF.load(Ordering::Relaxed))
}

fn env_override() -> Option<bool> {
    static FLAG: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    *FLAG.get_or_init(|| {
        std::env::var("WAHADESK_REDUCED_MOTION")
            .ok()
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    })
}

/// Apakah sistem operasi meminta gerak dikurangi, dibaca sekali saat
/// pertama dibutuhkan (start aplikasi). Windows: animasi area klien
/// (`SPI_GETCLIENTAREAANIMATION`, yang dimatikan oleh "Animation
/// effects" = Off di Accessibility > Visual effects) lewat FFI user32
/// langsung, tanpa crate tambahan. Platform lain: tidak diketahui,
/// anggap animasi penuh.
pub fn os_reduced_motion() -> bool {
    static FLAG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FLAG.get_or_init(read_os_reduced_motion)
}

#[cfg(windows)]
fn read_os_reduced_motion() -> bool {
    // SPI_GETCLIENTAREAANIMATION = 0x1042; pvParam menunjuk BOOL
    // "animasi diaktifkan". Gagal baca -> anggap animasi aktif.
    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoW(
            ui_action: u32,
            ui_param: u32,
            pv_param: *mut core::ffi::c_void,
            f_win_ini: u32,
        ) -> i32;
    }
    let mut animations_enabled: i32 = 1;
    let ok = unsafe {
        SystemParametersInfoW(
            0x1042,
            0,
            &mut animations_enabled as *mut i32 as *mut core::ffi::c_void,
            0,
        )
    };
    ok != 0 && animations_enabled == 0
}

#[cfg(not(windows))]
fn read_os_reduced_motion() -> bool {
    false
}

/// Reduced-motion efektif frame ini (env > preferensi > OS).
pub fn reduced_motion_resolved() -> bool {
    resolve_reduced_motion(motion_preference(), os_reduced_motion(), env_override())
}

// ----------------------------------------------------------------- zoom

pub const ZOOM_MIN: f32 = 0.8;
pub const ZOOM_MAX: f32 = 1.5;
pub const ZOOM_STEP: f32 = 0.1;

/// Jepit zoom ke rentang aman dan bulatkan ke kelipatan 0,05 agar
/// nilai tersimpan tidak melayang karena float.
pub fn clamp_zoom(z: f32) -> f32 {
    if !z.is_finite() {
        return 1.0;
    }
    ((z.clamp(ZOOM_MIN, ZOOM_MAX) * 20.0).round() / 20.0).clamp(ZOOM_MIN, ZOOM_MAX)
}

/// Zoom berikutnya untuk Ctrl+`+` (dir=1) / Ctrl+`-` (dir=-1).
pub fn step_zoom(current: f32, dir: i32) -> f32 {
    clamp_zoom(current + dir as f32 * ZOOM_STEP)
}

// -------------------------------------------------------- jendela pesan

/// Pesan terakhir yang dirender pada bukaan pertama sebuah chat.
/// Riwayat termuat dibatasi backend (50/halaman), tetapi cache sesi
/// bisa menumpuk jauh lebih banyak; merender semua bubble tiap frame
/// O(n) membuat scroll berat. Jendela ini membatasi kerja per frame
/// tanpa virtualisasi penuh yang berisiko (tinggi bubble variabel,
/// stick-to-bottom, FAB, menu konteks).
pub const MSG_WINDOW_INITIAL: usize = 150;
/// Tambahan pesan tiap klik "Muat pesan lebih lama".
pub const MSG_WINDOW_STEP: usize = 150;

/// Indeks pesan pertama yang dirender untuk `shown` pesan terakhir.
pub fn message_window_start(total: usize, shown: usize) -> usize {
    total.saturating_sub(shown.max(1))
}

// ----------------------------------------------------------- aksesibilitas

/// Daftarkan info AccessKit untuk widget gambar-sendiri: peran + nama
/// Bahasa Indonesia (+ status terpilih bila relevan). Tanpa fitur
/// `accesskit` di eframe ini tetap aman (hanya metadata respons).
pub fn a11y(
    resp: &egui::Response,
    typ: egui::WidgetType,
    label: impl Into<String>,
    selected: Option<bool>,
) {
    let label = label.into();
    let enabled = resp.enabled();
    resp.widget_info(move || egui::WidgetInfo {
        typ,
        enabled,
        label: Some(label.clone()),
        current_text_value: None,
        prev_text_value: None,
        selected,
        value: None,
        text_selection: None,
    });
}

/// Ring fokus eksplisit (hijau WhatsApp, 2 px) di sekeliling widget
/// yang sedang memegang fokus keyboard. `inset` > 0 menggambar di
/// dalam rect (baris daftar yang menempel tepi panel).
pub fn focus_ring(ui: &egui::Ui, resp: &egui::Response, radius: f32, inset: f32) {
    if resp.has_focus() {
        let rect = if inset > 0.0 {
            resp.rect.shrink(inset)
        } else {
            resp.rect.expand(2.0)
        };
        ui.painter().rect_stroke(
            rect,
            radius,
            egui::Stroke::new(2.0_f32, ACCENT_GREEN),
            egui::StrokeKind::Inside,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_golden_1440_unchanged() {
        let p = layout_plan(1440.0);
        assert_eq!(p.sidebar_w, 412.0);
        assert_eq!(p.chat_sidebar_w, 412.0);
        assert_eq!(p.drawer_w, 412.0);
        assert!(!p.drawer_overlay);
        assert!(!p.single_panel);
    }

    #[test]
    fn layout_breakpoints() {
        // Tepat di breakpoint: masih mode lebar.
        assert!(!layout_plan(1200.0).drawer_overlay);
        assert!(layout_plan(1199.0).drawer_overlay);
        assert_eq!(layout_plan(1000.0).sidebar_w, 412.0);
        // 900: sidebar 320, drawer overlay, belum satu panel;
        // kanvas = 900 - 64 - 320 = 516 (dulu 12 dengan drawer inline).
        let p = layout_plan(900.0);
        assert_eq!(p.sidebar_w, 320.0);
        assert!(p.drawer_overlay);
        assert!(!p.single_panel);
        // Di bawah 900: satu panel, daftar memenuhi sisa jendela.
        let p = layout_plan(899.0);
        assert!(p.single_panel);
        assert_eq!(p.chat_sidebar_w, 899.0 - NAV_RAIL_W);
        assert_eq!(p.sidebar_w, 320.0);
        // Minimum jendela 720: drawer overlay tetap muat.
        let p = layout_plan(WINDOW_MIN_W);
        assert!(p.single_panel && p.drawer_overlay);
        assert_eq!(p.chat_sidebar_w, 656.0);
        assert_eq!(p.drawer_w, 412.0);
        // Sangat sempit: drawer tidak melebihi sisa jendela.
        assert!(layout_plan(500.0).drawer_w <= 500.0 - NAV_RAIL_W);
        // Sidebar monoton tidak membesar saat jendela menyusut.
        let mut prev = 0.0;
        for w in (720..=1440).step_by(40) {
            let s = layout_plan(w as f32).sidebar_w;
            assert!(s >= prev, "sidebar menyusut saat jendela membesar di {w}");
            prev = s;
        }
    }

    #[test]
    fn motion_preference_resolution() {
        use MotionPreference::*;
        // Sistem mengikuti OS.
        assert!(resolve_reduced_motion(System, true, None));
        assert!(!resolve_reduced_motion(System, false, None));
        // Pilihan eksplisit menang atas OS.
        assert!(resolve_reduced_motion(Reduced, false, None));
        assert!(!resolve_reduced_motion(Full, true, None));
        // Env menang atas semuanya (harness/demo).
        assert!(resolve_reduced_motion(Full, false, Some(true)));
        assert!(!resolve_reduced_motion(Reduced, true, Some(false)));
        // Round-trip nilai setelan.
        for p in [System, Reduced, Full] {
            assert_eq!(MotionPreference::from_setting(p.as_setting()), Some(p));
        }
        assert_eq!(MotionPreference::from_setting("ngawur"), None);
    }

    #[test]
    fn zoom_clamp_and_step() {
        assert_eq!(clamp_zoom(1.0), 1.0);
        assert_eq!(clamp_zoom(0.1), ZOOM_MIN);
        assert_eq!(clamp_zoom(9.0), ZOOM_MAX);
        assert_eq!(clamp_zoom(f32::NAN), 1.0);
        assert_eq!(step_zoom(1.0, 1), 1.1);
        assert_eq!(step_zoom(1.0, -1), 0.9);
        assert_eq!(step_zoom(ZOOM_MAX, 1), ZOOM_MAX);
        assert_eq!(step_zoom(ZOOM_MIN, -1), ZOOM_MIN);
    }

    #[test]
    fn message_window_start_bounds() {
        assert_eq!(message_window_start(0, MSG_WINDOW_INITIAL), 0);
        assert_eq!(message_window_start(50, MSG_WINDOW_INITIAL), 0);
        assert_eq!(message_window_start(400, MSG_WINDOW_INITIAL), 250);
        assert_eq!(
            message_window_start(400, MSG_WINDOW_INITIAL + MSG_WINDOW_STEP),
            100
        );
        assert_eq!(message_window_start(400, 10_000), 0);
    }
}
