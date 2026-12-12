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
/// Hover background / chevron fade.
pub const DUR_HOVER: f32 = crate::theme::ANIM_FAST;
/// Tab / sidebar crossfade.
pub const DUR_TAB: f32 = crate::theme::ANIM_FAST;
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
    fn lerp_color_endpoints() {
        let a = egui::Color32::from_rgb(0, 0, 0);
        let b = egui::Color32::from_rgb(255, 255, 255);
        assert_eq!(lerp_color(a, b, 0.0), a);
        assert_eq!(lerp_color(a, b, 1.0), b);
    }
}
