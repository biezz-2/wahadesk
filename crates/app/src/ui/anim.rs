//! WhatsApp-like motion helpers.
//!
//! WhatsApp Web uses short (120-200 ms) ease-out transitions for drawers,
//! popovers, hovers and incoming messages. These helpers centralise that
//! timing/easing so every surface moves the same way, and they only request
//! repaints while an animation is actually running.

use eframe::egui;

/// Drawer / panel slide (WhatsApp info panel, emoji tray).
pub const DUR_DRAWER: f32 = crate::theme::ANIM_SLOW;
/// Emoji / attach tray slide-up.
pub const DUR_TRAY: f32 = crate::theme::ANIM_TRAY;
/// Popover / menu fade+scale.
pub const DUR_POPOVER: f32 = crate::theme::ANIM_POPOVER;
/// Hover background / chevron fade (masuk cepat, keluar lebih lambat
/// ala WhatsApp: 90 ms masuk, 150 ms keluar).
pub const DUR_HOVER: f32 = 0.09;
pub const DUR_HOVER_OUT: f32 = 0.15;
/// Tab / kolom-2 crossfade + geser 4 px.
pub const DUR_TAB: f32 = 0.15;
/// Menu konteks pesan: masuk 150 ms dari titik asal, keluar 100 ms.
pub const DUR_MENU: f32 = 0.15;
pub const DUR_MENU_EXIT: f32 = 0.10;
/// Popover utama keluar (menu opsi/sidebar/label/profil).
pub const DUR_POPOVER_EXIT: f32 = 0.10;
/// Drawer kanan keluar (ease-in).
pub const DUR_DRAWER_EXIT: f32 = 0.16;
/// Tray emoji/lampiran/stiker keluar.
pub const DUR_TRAY_EXIT: f32 = 0.12;
/// New message entrance.
pub const DUR_MESSAGE: f32 = crate::theme::ANIM_BASE;
/// Mic <-> send crossfade.
pub const DUR_COMPOSER_ACTION: f32 = crate::theme::ANIM_FAST;

#[derive(Clone, Copy)]
struct AnimState {
    from: f32,
    to: f32,
    start: f64,
    dur: f32,
}

/// Ease-out cubic: fast start, gentle settle (WhatsApp feel).
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Ease-in cubic: lambat di awal, cepat di akhir (animasi keluar).
pub fn ease_in_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t
}

/// Alpha tersisa saat animasi keluar dimulai pada `closing_since`
/// (detik jam egui). 1.0 tepat saat mulai menutup, 0.0 setelah `dur`
/// (atau seketika bila `dur <= 0`, mis. reduced-motion). Murni agar
/// bisa diuji tanpa konteks egui.
pub fn exit_alpha(closing_since: f64, now: f64, dur: f32) -> f32 {
    if dur <= 0.0 {
        return 0.0;
    }
    let t = ((now - closing_since) as f32 / dur).clamp(0.0, 1.0);
    1.0 - ease_in_cubic(t)
}

/// Posisi menu konteks dari titik asal `anchor` (rect chevron, atau
/// rect titik untuk klik kanan). Menu tampil di bawah anchor; sumbu
/// yang tidak muat dibalik ke sisi lain anchor, lalu di-clamp ke layar
/// (margin 8). `align_right` menyelaraskan tepi kanan menu ke tepi
/// kanan anchor (menu chevron WhatsApp); bila tidak, tepi kiri menu
/// di titik anchor (klik kanan). Mengembalikan `(pos, flip_x, flip_y)`;
/// flip dipakai untuk arah geser entrance agar menu "tumbuh" dari
/// titik asal. Murni agar bisa diuji.
pub fn menu_pos(
    anchor: egui::Rect,
    size: egui::Vec2,
    screen: egui::Rect,
    align_right: bool,
) -> (egui::Pos2, bool, bool) {
    let (x0, flip_x) = if align_right {
        let x = anchor.right() - size.x;
        if x < screen.left() + 8.0 {
            (anchor.left(), true)
        } else {
            (x, false)
        }
    } else {
        let x = anchor.left();
        if x + size.x > screen.right() - 8.0 {
            (anchor.right() - size.x, true)
        } else {
            (x, false)
        }
    };
    let y0 = anchor.bottom();
    let flip_y = y0 + size.y > screen.bottom() - 8.0;
    let y = if flip_y { anchor.top() - size.y } else { y0 };
    let pos = egui::pos2(
        x0.clamp(
            screen.left() + 8.0,
            (screen.right() - size.x - 8.0).max(screen.left() + 8.0),
        ),
        y.clamp(
            screen.top() + 8.0,
            (screen.bottom() - size.y - 8.0).max(screen.top() + 8.0),
        ),
    );
    (pos, flip_x, flip_y)
}

/// Reduced-motion: `WAHADESK_REDUCED_MOTION=1` makes every transition
/// instant (typing indicator excepted, it does not use these helpers).
pub fn reduced_motion() -> bool {
    static FLAG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FLAG.get_or_init(|| {
        std::env::var("WAHADESK_REDUCED_MOTION")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false)
    })
}

/// Animate a scalar toward `target` over `dur` seconds with ease-out cubic.
/// Re-targeting mid-flight continues from the current value, so rapid
/// open/close toggles never jump. Requests a repaint only while running.
pub fn anim_value(ctx: &egui::Context, id: egui::Id, target: f32, dur: f32) -> f32 {
    if reduced_motion() {
        return target;
    }
    let now = ctx.input(|i| i.time);
    let state = ctx.data_mut(|d| {
        let entry = d.get_temp_mut_or_insert_with::<AnimState>(id, || AnimState {
            from: target,
            to: target,
            start: now,
            dur,
        });
        if (entry.to - target).abs() > f32::EPSILON {
            // Continue from wherever the previous animation currently is.
            let cur = value_at(entry, now);
            *entry = AnimState {
                from: cur,
                to: target,
                start: now,
                dur,
            };
        }
        *entry
    });
    let value = value_at(&state, now);
    if (value - state.to).abs() > 0.001 {
        ctx.request_repaint();
    }
    value
}

fn value_at(state: &AnimState, now: f64) -> f32 {
    if state.dur <= 0.0 {
        return state.to;
    }
    let t = ((now - state.start) as f32 / state.dur).clamp(0.0, 1.0);
    state.from + (state.to - state.from) * ease_out_cubic(t)
}

/// Animate 0.0 (closed/off) <-> 1.0 (open/on).
pub fn anim_bool(ctx: &egui::Context, id: egui::Id, on: bool, dur: f32) -> f32 {
    anim_value(ctx, id, if on { 1.0 } else { 0.0 }, dur)
}

/// Seperti `anim_bool` tetapi durasi masuk/keluar berbeda (hover
/// 90/150, tray 180/120, drawer 200/160). Durasi dipilih dari arah
/// target saat animasi dimulai ulang, jadi membalik arah di tengah
/// jalan tetap mulus dari nilai saat ini.
pub fn anim_bool_asym(
    ctx: &egui::Context,
    id: egui::Id,
    on: bool,
    dur_in: f32,
    dur_out: f32,
) -> f32 {
    anim_value(
        ctx,
        id,
        if on { 1.0 } else { 0.0 },
        if on { dur_in } else { dur_out },
    )
}

/// Hover ala WhatsApp: masuk 90 ms, keluar 150 ms.
pub fn anim_hover(ctx: &egui::Context, id: egui::Id, hovered: bool) -> f32 {
    anim_bool_asym(ctx, id, hovered, DUR_HOVER, DUR_HOVER_OUT)
}

/// Fase popover (masuk + keluar) yang disimpan di data sementara egui,
/// agar pemanggil yang hanya memegang `open: bool` tetap mendapat
/// animasi keluar tanpa mengubah signature/state aplikasi.
#[derive(Clone, Copy, Default)]
struct PopoverPhase {
    was_open: bool,
    closing_since: Option<f64>,
}

/// Alpha popover untuk frame ini, atau `None` bila popover tidak perlu
/// dirender sama sekali (tertutup dan animasi keluar selesai).
///
/// - `open == true`: entrance ease-out `dur_in` (alpha 0->1), fase
///   keluar dibatalkan (membuka lagi di tengah fade-out langsung
///   kembali masuk dari alpha saat ini lewat `anim_bool`).
/// - transisi true->false: mulai fase keluar; alpha turun ease-in
///   selama `dur_out`, lalu `None`.
/// - reduced-motion: masuk/keluar seketika.
///
/// Pemanggil wajib menonaktifkan aksi klik selama fase keluar
/// (`open == false` tetapi alpha `Some`): render saja, jangan jalankan
/// aksi, agar klik yang menutup tidak ikut memicu item di bawahnya.
pub fn popover_alpha(
    ctx: &egui::Context,
    id: &'static str,
    open: bool,
    dur_in: f32,
    dur_out: f32,
) -> Option<f32> {
    let now = ctx.input(|i| i.time);
    let phase_id = egui::Id::new((id, "popover_phase"));
    let mut phase = ctx.data_mut(|d| {
        *d.get_temp_mut_or_insert_with::<PopoverPhase>(phase_id, PopoverPhase::default)
    });
    if open {
        phase.was_open = true;
        phase.closing_since = None;
        ctx.data_mut(|d| d.insert_temp(phase_id, phase));
        return Some(anim_bool(ctx, egui::Id::new(id), true, dur_in));
    }
    if phase.was_open {
        phase.was_open = false;
        phase.closing_since = Some(now);
    }
    let Some(since) = phase.closing_since else {
        // Tidak pernah terbuka (atau sudah selesai keluar): pastikan
        // entrance berikutnya mulai dari 0.
        let _ = anim_value(ctx, egui::Id::new(id), 0.0, 0.0);
        ctx.data_mut(|d| d.insert_temp(phase_id, phase));
        return None;
    };
    let alpha = if reduced_motion() {
        0.0
    } else {
        exit_alpha(since, now, dur_out)
    };
    if alpha <= 0.0 {
        phase.closing_since = None;
        let _ = anim_value(ctx, egui::Id::new(id), 0.0, 0.0);
        ctx.data_mut(|d| d.insert_temp(phase_id, phase));
        return None;
    }
    ctx.data_mut(|d| d.insert_temp(phase_id, phase));
    // Samakan state entrance dengan alpha keluar agar membuka lagi di
    // tengah fade-out melanjutkan dari titik yang sama.
    let _ = anim_value(ctx, egui::Id::new(id), alpha, 0.0);
    ctx.request_repaint();
    Some(alpha)
}

/// One-shot entrance progress for an item first seen at `first_seen` (seconds,
/// egui clock). Returns 1.0 once finished; requests repaint while running.
pub fn entrance(ctx: &egui::Context, first_seen: f64, dur: f32) -> f32 {
    if reduced_motion() {
        return 1.0;
    }
    let now = ctx.input(|i| i.time);
    let t = ((now - first_seen) as f32 / dur.max(0.001)).clamp(0.0, 1.0);
    if t < 1.0 {
        ctx.request_repaint();
    }
    ease_out_cubic(t)
}

/// Lerp two colours (for hover/selection background fades).
pub fn lerp_color(a: egui::Color32, b: egui::Color32, t: f32) -> egui::Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    egui::Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// Apply an alpha multiplier to a colour.
pub fn fade(color: egui::Color32, alpha: f32) -> egui::Color32 {
    let a = (color.a() as f32 * alpha.clamp(0.0, 1.0)).round() as u8;
    egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ease_out_cubic_endpoints_and_monotonic() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        let mut prev = 0.0;
        for i in 1..=20 {
            let v = ease_out_cubic(i as f32 / 20.0);
            assert!(v >= prev, "not monotonic at {i}");
            prev = v;
        }
        // Ease-out: more than half the distance in the first half of time.
        assert!(ease_out_cubic(0.5) > 0.8);
    }

    #[test]
    fn exit_alpha_endpoints_and_ease_in() {
        assert_eq!(exit_alpha(10.0, 10.0, 0.10), 1.0);
        assert_eq!(exit_alpha(10.0, 10.10, 0.10), 0.0);
        assert_eq!(exit_alpha(10.0, 11.0, 0.10), 0.0);
        // Durasi 0 (reduced-motion): langsung hilang.
        assert_eq!(exit_alpha(10.0, 10.0, 0.0), 0.0);
        // Ease-in: paruh pertama waktu alpha masih di atas 0.8.
        assert!(exit_alpha(10.0, 10.05, 0.10) > 0.8);
        assert_eq!(ease_in_cubic(0.0), 0.0);
        assert_eq!(ease_in_cubic(1.0), 1.0);
    }

    #[test]
    fn menu_pos_flips_and_clamps_both_axes() {
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1440.0, 900.0));
        let size = egui::vec2(240.0, 300.0);
        let point = |x: f32, y: f32| egui::Rect::from_min_size(egui::pos2(x, y), egui::Vec2::ZERO);
        // Klik kanan, ruang cukup: di bawah-kanan titik, tanpa flip.
        let (pos, fx, fy) = menu_pos(point(400.0, 200.0), size, screen, false);
        assert_eq!(pos, egui::pos2(400.0, 200.0));
        assert!(!fx && !fy);
        // Dekat tepi kanan/bawah: flip kedua sumbu dari titik asal.
        let (pos, fx, fy) = menu_pos(point(1400.0, 850.0), size, screen, false);
        assert_eq!(pos, egui::pos2(1160.0, 550.0));
        assert!(fx && fy);
        // Chevron: tepi kanan menu sejajar tepi kanan chevron, di bawahnya.
        let chev = egui::Rect::from_min_size(egui::pos2(900.0, 100.0), egui::vec2(24.0, 24.0));
        let (pos, fx, fy) = menu_pos(chev, size, screen, true);
        assert_eq!(pos, egui::pos2(684.0, 124.0));
        assert!(!fx && !fy);
        // Chevron dekat bawah: menu dibalik ke atas chevron.
        let chev_low = egui::Rect::from_min_size(egui::pos2(900.0, 800.0), egui::vec2(24.0, 24.0));
        let (pos, _, fy) = menu_pos(chev_low, size, screen, true);
        assert_eq!(pos, egui::pos2(684.0, 500.0));
        assert!(fy);
        // Anchor di luar layar: clamp ke margin 8.
        let (pos, _, _) = menu_pos(point(-50.0, -20.0), size, screen, false);
        assert_eq!(pos, egui::pos2(8.0, 8.0));
        // Menu lebih besar dari layar: tetap di margin kiri/atas.
        let (pos, _, _) = menu_pos(
            point(100.0, 100.0),
            egui::vec2(2000.0, 1200.0),
            screen,
            false,
        );
        assert_eq!(pos, egui::pos2(8.0, 8.0));
    }

    #[test]
    fn lerp_color_endpoints() {
        let a = egui::Color32::from_rgb(0, 0, 0);
        let b = egui::Color32::from_rgb(255, 255, 255);
        assert_eq!(lerp_color(a, b, 0.0), a);
        assert_eq!(lerp_color(a, b, 1.0), b);
    }
}
