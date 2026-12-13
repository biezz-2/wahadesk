use crate::theme::*;
use crate::ui::icons::{inline_icon, paint_icon, Icon};
use eframe::egui;

pub enum LoginAction {
    None,
    RefreshQr,
    OpenRemoteSettings,
    OpenHelp,
    CancelToChats,
    RequestPairingCode(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoginTab {
    #[default]
    Qr,
    PairingCode,
}

#[derive(Debug, Clone, Default)]
pub struct PairingUiState {
    pub tab: LoginTab,
    pub phone: String,
    pub code: Option<String>,
    pub expires_at: Option<f64>,
    pub loading: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
}

/// Screen 01: WhatsApp Web — Login (Light Mode 1440x900) — F3-02, F3-03, F3-04
/// - Canvas: `#FCF5EB`
/// - Header: 64px (`pad 16/40`), emblem `32x32` + wordmark `#25D366`
/// - Promo Card: `880x90`, `r=24`, `#FFFFFF`, stroke `1px #111B21`, `pad 20/32`, badge `48x48 #D9FDD3 r=12`, btn `132x44 #25D366 r=22`
/// - Login Card: `880x364`, `r=24`, `pad 44/52`, `gap 48`
///   - Left `486px`: "Scan to log in" 30px, subheading `#54656F`, 3 steps `24x24`, "Butuh bantuan? ↗" `#008069`, "Gunakan WAHA Remote ›"
///   - Right `240px`: QR `240x240` stroke `#E9EDEF` `r=12`, optional center badge `48x48` (ECC H), checkbox `18x18 #008069`, refresh button
/// - Footer: 2 lines with `Icon::Lock`
pub fn render_login_screen(
    ui: &mut egui::Ui,
    session_name: &str,
    qr_texture: Option<&egui::TextureHandle>,
    stay_logged_in: &mut bool,
    has_other_connected: bool,
    pairing: &mut PairingUiState,
) -> LoginAction {
    let mut action = LoginAction::None;

    egui::Frame::new()
        .fill(LOGIN_BG)
        .inner_margin(egui::Margin::ZERO)
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());

            // F3-02: Login Top Header (64px, pad 16/40)
            egui::Frame::new()
                .fill(LOGIN_BG)
                .inner_margin(egui::Margin::symmetric(40, 16))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(32.0);
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(32.0, 32.0),
                            egui::Sense::hover(),
                        );
                        ui.painter()
                            .circle_filled(rect.center(), 16.0, BRAND_WA_GREEN);
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "W",
                            font_bold(16.0),
                            egui::Color32::WHITE,
                        );
                        ui.add_space(8.0);
                        ui.label(rich_bold("WahaDesk", 20.0, BRAND_WA_GREEN));

                        if has_other_connected {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(rich_medium(
                                                "Kembali ke Chat",
                                                13.0,
                                                LOGIN_TEXT,
                                            ))
                                            .fill(LOGIN_CARD)
                                            .stroke(egui::Stroke::new(1.0_f32, LOGIN_BORDER))
                                            .corner_radius(egui::CornerRadius::same(18))
                                            .min_size(egui::vec2(144.0, 36.0)),
                                        )
                                        .clicked()
                                    {
                                        action = LoginAction::CancelToChats;
                                    }
                                },
                            );
                        }
                    });
                });

            // Center Wrapper
            egui::ScrollArea::vertical()
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    ui.add_space(28.0);
                    ui.vertical_centered(|ui| {
                        let card_w = (ui.available_width() - 80.0).clamp(620.0, LOGIN_CARD_W);
                        let radius = LOGIN_CARD_RADIUS as u8;

                        // F3-03: Promo Card (880x90, r=24, #FFFFFF, stroke 1px #111B21, pad 20/32)
                        egui::Frame::new()
                            .fill(LOGIN_CARD)
                            .corner_radius(egui::CornerRadius::same(radius))
                            .stroke(egui::Stroke::new(1.0_f32, LOGIN_BORDER))
                            .inner_margin(egui::Margin::symmetric(32, 20))
                            .show(ui, |ui| {
                                ui.set_width(card_w - 64.0);
                                ui.set_min_height(50.0);
                                ui.horizontal(|ui| {
                                    let (ic, _) = ui.allocate_exact_size(
                                        egui::vec2(48.0, 48.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(ic, 12.0, ACTIVE_PILL_TEXT);
                                    ui.painter().rect_stroke(
                                        ic,
                                        12.0,
                                        egui::Stroke::new(1.0_f32, LOGIN_BORDER),
                                        egui::StrokeKind::Inside,
                                    );
                                    paint_icon(
                                        ui,
                                        Icon::Desktop,
                                        egui::Rect::from_center_size(
                                            ic.center(),
                                            egui::vec2(22.0, 22.0),
                                        ),
                                        LOGIN_TEXT,
                                    );
                                    ui.add_space(16.0);
                                    ui.vertical(|ui| {
                                        ui.label(rich_semibold(
                                            "WahaDesk Desktop untuk Windows",
                                            15.5,
                                            LOGIN_TEXT,
                                        ));
                                        ui.label(rich_regular(
                                            "Klien tidak resmi — berjalan lokal tanpa Docker atau terhubung ke WAHA Remote.",
                                            13.0,
                                            LOGIN_SUBTEXT,
                                        ));
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(rich_semibold(
                                                        "WAHA Remote",
                                                        13.0,
                                                        LOGIN_TEXT,
                                                    ))
                                                    .fill(BRAND_WA_GREEN)
                                                    .stroke(egui::Stroke::new(1.0_f32, LOGIN_BORDER))
                                                    .corner_radius(egui::CornerRadius::same(22))
                                                    .min_size(egui::vec2(132.0, 44.0)),
                                                )
                                                .clicked()
                                            {
                                                action = LoginAction::OpenRemoteSettings;
                                            }
                                        },
                                    );
                                });
                            });

                        ui.add_space(24.0);

                        ui.horizontal(|ui| {
                            for (tab, label) in [
                                (LoginTab::Qr, "Kode QR"),
                                (LoginTab::PairingCode, "Kode pairing"),
                            ] {
                                let selected = pairing.tab == tab;
                                let btn = egui::Button::new(rich_semibold(
                                    label,
                                    13.5,
                                    if selected { egui::Color32::WHITE } else { LOGIN_TEXT },
                                ))
                                .fill(if selected { BRAND_TEAL_DARK } else { LOGIN_CARD })
                                .stroke(egui::Stroke::new(1.0_f32, LOGIN_BORDER))
                                .corner_radius(egui::CornerRadius::same(18))
                                .min_size(egui::vec2(150.0, 36.0));
                                if ui.add(btn).clicked() {
                                    pairing.tab = tab;
                                }
                                ui.add_space(8.0);
                            }
                        });
                        ui.add_space(16.0);
                        if pairing.tab == LoginTab::PairingCode {
                            action = render_pairing_panel(ui, session_name, pairing, card_w);
                        } else {
                        // F3-04: Main Login Card (880x364, r=24, pad 44/52, gap 48)
                        egui::Frame::new()
                            .fill(LOGIN_CARD)
                            .corner_radius(egui::CornerRadius::same(radius))
                            .stroke(egui::Stroke::new(1.0_f32, LOGIN_BORDER))
                            .inner_margin(egui::Margin::symmetric(52, 44))
                            .show(ui, |ui| {
                                ui.set_width(card_w - 104.0);
                                ui.set_min_height(276.0);

                                ui.horizontal_top(|ui| {
                                    // Left column (486px target)
                                    let left_w = (card_w - 104.0 - LOGIN_QR_SIZE - 48.0).clamp(260.0, 486.0);
                                    ui.vertical(|ui| {
                                        ui.set_width(left_w);

                                        ui.label(rich_regular("Scan to log in", 30.0, LOGIN_TEXT));
                                        ui.add_space(6.0);
                                        ui.label(rich_regular(
                                            format!(
                                                "Sesi: {session_name} · Tautkan perangkat WhatsApp Anda dengan aman."
                                            ),
                                            14.0,
                                            LOGIN_SUBTEXT,
                                        ));
                                        ui.add_space(24.0);

                                        let steps = [
                                            ("1", "Buka WhatsApp di kamera/telepon Anda"),
                                            (
                                                "2",
                                                "Ketuk Menu atau Pengaturan lalu pilih Perangkat tertaut",
                                            ),
                                            (
                                                "3",
                                                "Ketuk Tautkan perangkat dan arahkan ke kode QR di samping",
                                            ),
                                        ];
                                        for (num, text) in steps {
                                            ui.horizontal(|ui| {
                                                let (r, _) = ui.allocate_exact_size(
                                                    egui::vec2(24.0, 24.0),
                                                    egui::Sense::hover(),
                                                );
                                                ui.painter().circle_stroke(
                                                    r.center(),
                                                    11.5_f32,
                                                    egui::Stroke::new(1.0_f32, LOGIN_BORDER),
                                                );
                                                ui.painter().text(
                                                    r.center(),
                                                    egui::Align2::CENTER_CENTER,
                                                    num,
                                                    font_medium(12.0),
                                                    LOGIN_TEXT,
                                                );
                                                ui.add_space(12.0);
                                                ui.add(
                                                    egui::Label::new(rich_regular(
                                                        text, 15.0, LOGIN_TEXT,
                                                    ))
                                                    .wrap(),
                                                );
                                            });
                                            ui.add_space(14.0);
                                        }

                                        ui.add_space(10.0);
                                        if ui
                                            .add(
                                                egui::Button::new(rich_medium(
                                                    "Butuh bantuan? ↗",
                                                    13.5,
                                                    BRAND_TEAL_DARK,
                                                ))
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            action = LoginAction::OpenHelp;
                                        }
                                        ui.add_space(4.0);
                                        if ui
                                            .add(
                                                egui::Button::new(rich_semibold(
                                                    "Gunakan WAHA Remote ›",
                                                    13.5,
                                                    LOGIN_TEXT,
                                                ))
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            action = LoginAction::OpenRemoteSettings;
                                        }
                                    });

                                    ui.add_space(48.0);

                                    // Right column (240px): QR 240x240 + center badge 48x48 + checkbox 18x18 #008069 + refresh
                                    ui.vertical_centered(|ui| {
                                        ui.set_width(LOGIN_QR_SIZE + 16.0);
                                        let qr_box_resp = egui::Frame::new()
                                            .fill(egui::Color32::WHITE)
                                            .corner_radius(egui::CornerRadius::same(12))
                                            .stroke(egui::Stroke::new(1.0_f32, BORDER_LIGHT_QR))
                                            .inner_margin(egui::Margin::same(8))
                                            .show(ui, |ui| {
                                                if let Some(tex) = qr_texture {
                                                    let img_resp = ui.image((
                                                        tex.id(),
                                                        egui::vec2(LOGIN_QR_SIZE, LOGIN_QR_SIZE),
                                                    ));
                                                    // Optional 48x48 center emblem (safe with ECC Level H)
                                                    let c = img_resp.rect.center();
                                                    ui.painter().circle_filled(
                                                        c,
                                                        24.0,
                                                        egui::Color32::WHITE,
                                                    );
                                                    ui.painter().circle_filled(
                                                        c,
                                                        20.0,
                                                        LOGIN_BORDER,
                                                    );
                                                    ui.painter().text(
                                                        c,
                                                        egui::Align2::CENTER_CENTER,
                                                        "W",
                                                        font_bold(18.0),
                                                        egui::Color32::WHITE,
                                                    );
                                                } else {
                                                    ui.allocate_ui_with_layout(
                                                        egui::vec2(LOGIN_QR_SIZE, LOGIN_QR_SIZE),
                                                        egui::Layout::centered_and_justified(
                                                            egui::Direction::TopDown,
                                                        ),
                                                        |ui| {
                                                            ui.vertical_centered(|ui| {
                                                                ui.add_space(92.0);
                                                                ui.spinner();
                                                                ui.add_space(8.0);
                                                                ui.label(rich_regular(
                                                                    "Memuat kode QR...",
                                                                    13.0,
                                                                    LOGIN_SUBTEXT,
                                                                ));
                                                            });
                                                        },
                                                    );
                                                }
                                            });
                                        let _ = qr_box_resp;

                                        ui.add_space(14.0);
                                        // Custom 18x18 #008069 checkbox (F3-04 & F3-05)
                                        ui.horizontal(|ui| {
                                            let (cb_rect, cb_resp) = ui.allocate_exact_size(
                                                egui::vec2(18.0, 18.0),
                                                egui::Sense::click(),
                                            );
                                            if *stay_logged_in {
                                                ui.painter().rect_filled(
                                                    cb_rect,
                                                    4.0,
                                                    BRAND_TEAL_DARK,
                                                );
                                                paint_icon(
                                                    ui,
                                                    Icon::Check,
                                                    cb_rect.shrink(3.0),
                                                    egui::Color32::WHITE,
                                                );
                                            } else {
                                                ui.painter().rect_stroke(
                                                    cb_rect,
                                                    4.0,
                                                    egui::Stroke::new(1.5_f32, LOGIN_SUBTEXT),
                                                    egui::StrokeKind::Inside,
                                                );
                                            }
                                            ui.add_space(8.0);
                                            let lbl_resp = ui
                                                .add(
                                                    egui::Label::new(rich_regular(
                                                        "Tetap masuk di perangkat ini",
                                                        13.0,
                                                        LOGIN_TEXT,
                                                    ))
                                                    .sense(egui::Sense::click()),
                                                );
                                            if cb_resp.clicked() || lbl_resp.clicked() {
                                                *stay_logged_in = !*stay_logged_in;
                                            }
                                        });

                                        ui.add_space(10.0);
                                        let ref_resp = ui.add(
                                            egui::Button::new(rich_medium(
                                                "Segarkan QR",
                                                12.5,
                                                LOGIN_TEXT,
                                            ))
                                            .fill(egui::Color32::from_rgb(0xF0, 0xF2, 0xF5))
                                            .stroke(egui::Stroke::new(1.0_f32, BORDER_LIGHT_QR))
                                            .corner_radius(egui::CornerRadius::same(17))
                                            .min_size(egui::vec2(138.0, 34.0)),
                                        );
                                        if ref_resp.clicked() {
                                            action = LoginAction::RefreshQr;
                                        }
                                    });
                                });
                            });

                        } // tab QR
                        ui.add_space(20.0);

                        // F11-05 & Lampiran A: Explicit unofficial-client onboarding disclaimer
                        egui::Frame::new()
                            .fill(egui::Color32::from_rgb(0xFF, 0xF8, 0xE7))
                            .corner_radius(egui::CornerRadius::same(14))
                            .stroke(egui::Stroke::new(
                                1.0_f32,
                                egui::Color32::from_rgb(0xD9, 0x77, 0x06),
                            ))
                            .inner_margin(egui::Margin::symmetric(20, 12))
                            .show(ui, |ui| {
                                ui.set_width(card_w - 40.0);
                                ui.vertical(|ui| {
                                    ui.label(rich_semibold(
                                        "Pemberitahuan Klien Tidak Resmi (F11-05)",
                                        13.0,
                                        LOGIN_TEXT,
                                    ));
                                    ui.add_space(3.0);
                                    ui.add(
                                        egui::Label::new(rich_regular(
                                            "WahaDesk adalah klien desktop WhatsApp tidak resmi dan tidak berafiliasi dengan WhatsApp/Meta. Menautkan akun ke klien tidak resmi memiliki risiko pembatasan sesuai Ketentuan Layanan WhatsApp. Chat dengan status Restricted Chat tetap tertahan di ponsel utama. Asisten AI dan Panggilan mati secara default; lihat docs/ASSISTANT_PRIVACY.md sebelum mengaktifkannya.",
                                            12.0,
                                            LOGIN_SUBTEXT,
                                        ))
                                        .wrap(),
                                    );
                                });
                            });

                        ui.add_space(16.0);

                        // F3-04: 2-line Footer with Lock icon
                        ui.label(rich_regular(
                            "Klien desktop tidak resmi (WahaDesk). Pastikan akun sesuai kebijakan penggunaan Anda.",
                            13.0,
                            LOGIN_TEXT,
                        ));
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            inline_icon(ui, Icon::Lock, 13.0, LOGIN_SUBTEXT);
                            ui.add_space(5.0);
                            ui.label(rich_regular(
                                "Pesan pribadi Anda terenkripsi secara end-to-end · Privasi Lokal",
                                12.0,
                                LOGIN_SUBTEXT,
                            ));
                        });
                        ui.add_space(28.0);
                    });
                });
        });

    action
}

/// Panel tab Kode pairing: input nomor internasional, kode 8
/// karakter berkelompok, salin, hitung mundur, minta kode baru,
/// galat jujur (tidak pernah kode palsu).
fn render_pairing_panel(
    ui: &mut egui::Ui,
    session_name: &str,
    pairing: &mut PairingUiState,
    card_w: f32,
) -> LoginAction {
    let mut action = LoginAction::None;
    let now = ui.input(|i| i.time);
    egui::Frame::new()
        .fill(LOGIN_CARD)
        .corner_radius(egui::CornerRadius::same(LOGIN_CARD_RADIUS as u8))
        .stroke(egui::Stroke::new(1.0_f32, LOGIN_BORDER))
        .inner_margin(egui::Margin::symmetric(52, 40))
        .show(ui, |ui| {
            ui.set_width(card_w - 104.0);
            ui.label(rich_regular("Masuk dengan kode pairing", 28.0, LOGIN_TEXT));
            ui.add_space(6.0);
            ui.label(rich_regular(
                format!("Sesi: {session_name} - tautkan tanpa memindai QR."),
                14.0,
                LOGIN_SUBTEXT,
            ));
            ui.add_space(18.0);
            for (num, text) in [
                ("1", "Masukkan nomor WhatsApp format internasional (contoh +62...)"),
                ("2", "Di ponsel: Pengaturan > Perangkat tertaut > Tautkan perangkat"),
                ("3", "Ketuk Tautkan dengan nomor telepon lalu masukkan kode 8 karakter"),
            ] {
                ui.horizontal(|ui| {
                    let (r, _) =
                        ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
                    ui.painter().circle_stroke(
                        r.center(),
                        11.5_f32,
                        egui::Stroke::new(1.0_f32, LOGIN_BORDER),
                    );
                    ui.painter().text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        num,
                        font_medium(12.0),
                        LOGIN_TEXT,
                    );
                    ui.add_space(12.0);
                    ui.add(egui::Label::new(rich_regular(text, 15.0, LOGIN_TEXT)).wrap());
                });
                ui.add_space(12.0);
            }
            ui.add_space(6.0);
            ui.label(rich_medium("Nomor telepon (format internasional)", 13.0, LOGIN_TEXT));
            ui.add_space(6.0);
            let input = ui.add(
                egui::TextEdit::singleline(&mut pairing.phone)
                    .hint_text("+62 812-3456-7890")
                    .desired_width(360.0)
                    .font(font_regular(16.0)),
            );
            let submit = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.add_space(14.0);
            let expired = pairing.expires_at.map(|t| now >= t).unwrap_or(false);
            let btn_label = if pairing.loading {
                "Meminta kode..."
            } else if pairing.code.is_some() {
                "Minta kode baru"
            } else {
                "Minta kode pairing"
            };
            let btn = ui.add_enabled(
                !pairing.loading,
                egui::Button::new(rich_semibold(btn_label, 14.0, egui::Color32::WHITE))
                    .fill(BRAND_TEAL_DARK)
                    .corner_radius(egui::CornerRadius::same(22))
                    .min_size(egui::vec2(220.0, 44.0)),
            );
            if (btn.clicked() || submit) && !pairing.loading {
                action = LoginAction::RequestPairingCode(pairing.phone.clone());
            }
            if pairing.loading {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(rich_regular(
                        "Menghubungi WhatsApp untuk kode pairing...",
                        13.0,
                        LOGIN_SUBTEXT,
                    ));
                });
            }
            if let Some(code) = pairing.code.clone() {
                ui.add_space(22.0);
                ui.label(rich_medium("Kode pairing Anda", 13.0, LOGIN_TEXT));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    egui::Frame::new()
                        .fill(egui::Color32::from_rgb(0xF0, 0xF2, 0xF5))
                        .corner_radius(egui::CornerRadius::same(12))
                        .stroke(egui::Stroke::new(1.0_f32, LOGIN_BORDER))
                        .inner_margin(egui::Margin::symmetric(24, 14))
                        .show(ui, |ui| {
                            ui.label(rich_bold(&code, 34.0, LOGIN_TEXT));
                        });
                    ui.add_space(12.0);
                    if ui
                        .add(
                            egui::Button::new(rich_medium("Salin kode", 13.0, LOGIN_TEXT))
                                .fill(LOGIN_CARD)
                                .stroke(egui::Stroke::new(1.0_f32, LOGIN_BORDER))
                                .corner_radius(egui::CornerRadius::same(18))
                                .min_size(egui::vec2(120.0, 38.0)),
                        )
                        .clicked()
                    {
                        ui.ctx().copy_text(code.replace('-', ""));
                        pairing.notice = Some("Kode disalin.".into());
                    }
                });
                ui.add_space(10.0);
                if expired {
                    ui.label(rich_medium(
                        "Kode kemungkinan sudah kedaluwarsa. Minta kode baru di atas.",
                        13.0,
                        egui::Color32::from_rgb(0xB3, 0x26, 0x1E),
                    ));
                } else if let Some(exp) = pairing.expires_at {
                    let sisa = (exp - now).ceil().max(0.0) as u64;
                    ui.label(rich_regular(
                        format!(
                            "Segera masukkan di ponsel. Jendela login tersisa sekitar {}:{:02}.",
                            sisa / 60,
                            sisa % 60
                        ),
                        13.0,
                        LOGIN_SUBTEXT,
                    ));
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(500));
                } else {
                    ui.label(rich_regular(
                        "Segera masukkan di ponsel; kode pairing berumur pendek.",
                        13.0,
                        LOGIN_SUBTEXT,
                    ));
                }
            }
            if let Some(err) = &pairing.error {
                ui.add_space(14.0);
                ui.add(
                    egui::Label::new(rich_medium(
                        err.clone(),
                        13.5,
                        egui::Color32::from_rgb(0xB3, 0x26, 0x1E),
                    ))
                    .wrap(),
                );
            }
            if let Some(notice) = &pairing.notice {
                ui.add_space(10.0);
                ui.label(rich_regular(notice.clone(), 13.0, BRAND_TEAL_DARK));
            }
            ui.add_space(16.0);
            ui.add(
                egui::Label::new(rich_regular(
                    "Bila server WAHA Remote tidak mendukung kode pairing, galatnya ditampilkan apa adanya; gunakan tab Kode QR sebagai cadangan.",
                    12.5,
                    LOGIN_SUBTEXT,
                ))
                .wrap(),
            );
        });
    action
}

/// Screen 05: WhatsApp Web — Loading (Sinkronisasi) — F3-06
/// - Canvas: `#161717`
/// - Center stack (`420x260`, `gap 18`):
///   - Logo `56x56` (`#2A2F32`, `r=14`, glyph `#8696A0`)
///   - Progress track `340x4` (`#2A2F32`) with `#21C063` real progress (`Some(0..=1)`) or smooth indeterminate sweep
///   - Title `"WahaDesk"` (`18px` SemiBold)
///   - E2EE row (`Icon::Lock` + `"Terenkripsi secara end-to-end"`)
///   - `"Jangan tutup jendela ini. Pesan Anda sedang diunduh."`
pub fn render_loading_screen(ui: &mut egui::Ui, progress: Option<f32>, subtitle: &str) {
    let time = ui.input(|i| i.time) as f32;
    if progress.is_none() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
    }

    egui::Frame::new()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::ZERO)
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.centered_and_justified(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(420.0, 260.0),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        // Logo 56x56 (#2A2F32, r=14, glyph #8696A0)
                        let (logo_rect, _) =
                            ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
                        ui.painter().rect_filled(logo_rect, 14.0, BG_SELECTED);
                        ui.painter().text(
                            logo_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "WD",
                            font_bold(20.0),
                            TEXT_SECONDARY,
                        );

                        ui.add_space(18.0);

                        // Progress Track (340x4, #2A2F32) + #21C063 fill
                        let (track_rect, _) =
                            ui.allocate_exact_size(egui::vec2(340.0, 4.0), egui::Sense::hover());
                        ui.painter().rect_filled(track_rect, 2.0, BG_SELECTED);
                        if let Some(pct) = progress {
                            let clamped = pct.clamp(0.0, 1.0);
                            let fill_w = track_rect.width() * clamped;
                            if fill_w > 0.0 {
                                let bar = egui::Rect::from_min_size(
                                    track_rect.min,
                                    egui::vec2(fill_w, track_rect.height()),
                                );
                                ui.painter().rect_filled(bar, 2.0, ACCENT_GREEN);
                            }
                        } else {
                            let frac = (time * 0.45) % 1.0;
                            let bar_w = 112.0;
                            let start_x =
                                track_rect.left() + frac * (track_rect.width() + bar_w) - bar_w;
                            let bar_rect = egui::Rect::from_min_max(
                                egui::pos2(start_x.max(track_rect.left()), track_rect.top()),
                                egui::pos2(
                                    (start_x + bar_w).min(track_rect.right()),
                                    track_rect.bottom(),
                                ),
                            );
                            if bar_rect.width() > 0.0 {
                                ui.painter().rect_filled(bar_rect, 2.0, ACCENT_GREEN);
                            }
                        }

                        ui.add_space(18.0);
                        ui.label(rich_semibold("WahaDesk", 18.0, TEXT_PRIMARY));

                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            inline_icon(ui, Icon::Lock, 13.0, TEXT_SECONDARY);
                            ui.add_space(5.0);
                            ui.label(rich_regular(
                                "Terenkripsi secara end-to-end",
                                12.5,
                                TEXT_SECONDARY,
                            ));
                        });

                        ui.add_space(10.0);
                        ui.label(rich_regular(
                            if subtitle.is_empty() {
                                "Jangan tutup jendela ini. Pesan Anda sedang diunduh."
                            } else {
                                subtitle
                            },
                            12.5,
                            TEXT_SECONDARY,
                        ));
                    },
                );
            });
        });
}
