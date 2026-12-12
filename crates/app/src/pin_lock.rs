use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use eframe::egui;

use crate::theme::*;

/// Validates PIN rules (4 to 8 ASCII digits).
pub fn validate_pin_format(pin: &str) -> Result<(), String> {
    let trimmed = pin.trim();
    if !(4..=8).contains(&trimmed.len()) {
        return Err("PIN harus terdiri dari 4 hingga 8 digit angka.".to_string());
    }
    if !trimmed.chars().all(|c| c.is_ascii_digit()) {
        return Err("PIN hanya boleh berisi angka 0–9.".to_string());
    }
    Ok(())
}

/// F6-09 & D5: Hashes a local chat-lock PIN using Argon2id with a cryptographically random salt.
/// The plaintext PIN is NEVER logged or stored in SQLite.
pub fn hash_pin_argon2id(pin: &str) -> Result<String, String> {
    validate_pin_format(pin)?;
    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::default();
    argon2
        .hash_password(pin.trim().as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| format!("Gagal mengenkripsi PIN: {e}"))
}

/// F6-09 & D5: Constant-time Argon2id PIN verification.
pub fn verify_pin_argon2id(pin: &str, phc_hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(phc_hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(pin.trim().as_bytes(), &parsed)
        .is_ok()
}

#[derive(Default)]
pub struct PinDialogState {
    pub open: bool,
    pub old_pin: String,
    pub new_pin: String,
    pub confirm_pin: String,
    pub error: Option<String>,
    /// Optional chat_id waiting to be locked as soon as the PIN is created.
    pub pending_lock_chat_id: Option<String>,
}

pub enum PinDialogAction {
    None,
    Saved {
        new_hash: String,
        pending_lock_chat_id: Option<String>,
    },
    Cancelled,
}

/// L27 / F6-09: Dialog to create or change the local Argon2id chat-lock PIN.
pub fn render_pin_setup_dialog(
    ctx: &egui::Context,
    state: &mut PinDialogState,
    existing_hash: Option<&str>,
) -> PinDialogAction {
    if !state.open {
        return PinDialogAction::None;
    }

    let mut action = PinDialogAction::None;
    let is_changing = existing_hash.is_some();
    let title = if is_changing {
        "Ubah PIN Kunci Obrolan"
    } else {
        "Buat PIN Kunci Obrolan"
    };

    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.label(rich_regular(
                "PIN 4–8 digit disimpan secara lokal sebagai hash Argon2id (tidak pernah disimpan polos).",
                12.5,
                TEXT_SECONDARY,
            ));
            ui.add_space(4.0);
            ui.label(rich_regular(
                "Catatan: Kunci chat pada desktop berlaku hanya di komputer ini bila engine tidak mendukung sinkronisasi kunci.",
                11.5,
                TEXT_DIM,
            ));
            ui.add_space(12.0);

            if is_changing {
                ui.label(rich_medium("PIN saat ini", 12.0, TEXT_PRIMARY));
                ui.add(
                    egui::TextEdit::singleline(&mut state.old_pin)
                        .password(true)
                        .hint_text("Masukkan PIN lama")
                        .desired_width(340.0),
                );
                ui.add_space(8.0);
            }

            ui.label(rich_medium("PIN baru (4–8 digit)", 12.0, TEXT_PRIMARY));
            ui.add(
                egui::TextEdit::singleline(&mut state.new_pin)
                    .password(true)
                    .hint_text("Contoh: 4829")
                    .desired_width(340.0),
            );
            ui.add_space(8.0);

            ui.label(rich_medium("Konfirmasi PIN baru", 12.0, TEXT_PRIMARY));
            ui.add(
                egui::TextEdit::singleline(&mut state.confirm_pin)
                    .password(true)
                    .hint_text("Ulangi PIN baru")
                    .desired_width(340.0),
            );

            if let Some(ref err) = state.error {
                ui.add_space(6.0);
                ui.label(rich_regular(err, 12.0, ACCENT_DANGER));
            }

            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if ui.button("Batal").clicked() {
                    state.old_pin.clear();
                    state.new_pin.clear();
                    state.confirm_pin.clear();
                    state.error = None;
                    state.pending_lock_chat_id = None;
                    state.open = false;
                    action = PinDialogAction::Cancelled;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save_btn = egui::Button::new(rich_semibold(
                        "Simpan PIN",
                        13.0,
                        egui::Color32::from_rgb(0x0A, 0x0A, 0x0A),
                    ))
                    .fill(ACCENT_GREEN)
                    .corner_radius(egui::CornerRadius::same(16));
                    if ui.add(save_btn).clicked() {
                        if let Some(existing) = existing_hash {
                            if !verify_pin_argon2id(&state.old_pin, existing) {
                                state.error = Some("PIN saat ini tidak cocok.".into());
                                return;
                            }
                        }
                        if let Err(e) = validate_pin_format(&state.new_pin) {
                            state.error = Some(e);
                            return;
                        }
                        if state.new_pin.trim() != state.confirm_pin.trim() {
                            state.error = Some("Konfirmasi PIN tidak sama.".into());
                            return;
                        }
                        match hash_pin_argon2id(&state.new_pin) {
                            Ok(new_hash) => {
                                let pending = state.pending_lock_chat_id.take();
                                state.old_pin.clear();
                                state.new_pin.clear();
                                state.confirm_pin.clear();
                                state.error = None;
                                state.open = false;
                                action = PinDialogAction::Saved {
                                    new_hash,
                                    pending_lock_chat_id: pending,
                                };
                            }
                            Err(e) => state.error = Some(e),
                        }
                    }
                });
            });
        });

    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f6_09_argon2id_pin_hashes_uniquely_and_never_stores_plaintext() {
        let h1 = hash_pin_argon2id("482910").expect("valid 6-digit pin must hash");
        let h2 = hash_pin_argon2id("482910").expect("same pin hashes with new random salt");
        assert!(h1.starts_with("$argon2id$"), "must use argon2id PHC format");
        assert!(
            !h1.contains("482910"),
            "plaintext PIN must never appear in hash"
        );
        assert_ne!(h1, h2, "random salt must make hashes distinct");

        assert!(verify_pin_argon2id("482910", &h1));
        assert!(verify_pin_argon2id("482910", &h2));
        assert!(!verify_pin_argon2id("482911", &h1));
        assert!(!verify_pin_argon2id("", &h1));
    }

    #[test]
    fn f6_09_pin_validation_rejects_short_long_or_non_digit() {
        assert!(validate_pin_format("123").is_err());
        assert!(validate_pin_format("123456789").is_err());
        assert!(validate_pin_format("12ab").is_err());
        assert!(validate_pin_format("1234").is_ok());
        assert!(validate_pin_format("12345678").is_ok());
    }
}
