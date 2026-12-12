use crate::theme::*;
use crate::ui::icons::{inline_icon, Icon};
use eframe::egui;
use wahadesk_calls::{
    windows_permission_denied_guidance, AudioPipelineConfig, DeviceKind, DeviceManager,
    PermissionState, VideoPipelineConfig,
};

/// F10-02, F10-03, F10-04: preferensi perangkat audio & kamera (belum tersambung ke perangkat nyata).
pub fn render_device_selector(
    ui: &mut egui::Ui,
    devices: &mut DeviceManager,
    audio_cfg: &mut AudioPipelineConfig,
    video_cfg: &mut VideoPipelineConfig,
) -> bool {
    let mut changed = false;

    egui::Frame::new()
        .fill(BG_MEDIA_CARD)
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(16))
        .stroke(egui::Stroke::new(1.0_f32, BORDER_DRAWER))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                inline_icon(ui, Icon::Settings, 16.0, ACCENT_GREEN);
                ui.label(rich_semibold(
                    "Preferensi Perangkat Audio & Kamera (belum dipakai panggilan sungguhan)",
                    14.5,
                    TEXT_BRIGHT,
                ));
            });
            ui.add_space(10.0);

            // Audio Input selector
            let cur_in = devices
                .selection
                .audio_input_id
                .clone()
                .unwrap_or_default();
            let cur_in_name = devices
                .list_by_kind(DeviceKind::AudioInput)
                .into_iter()
                .find(|d| d.id == cur_in)
                .map(|d| d.name.clone())
                .unwrap_or_else(|| "Tidak ada mikrofon".into());

            ui.horizontal(|ui| {
                ui.label(rich_medium("Mikrofon:", 13.0, TEXT_PRIMARY));
                egui::ComboBox::from_id_salt("calls_audio_in_select")
                    .selected_text(cur_in_name)
                    .show_ui(ui, |ui| {
                        let items: Vec<(String, String)> = devices
                            .list_by_kind(DeviceKind::AudioInput)
                            .into_iter()
                            .map(|d| (d.id.clone(), d.name.clone()))
                            .collect();
                        for (id, name) in items {
                            if ui.selectable_label(cur_in == id, &name).clicked() {
                                devices.select_device(DeviceKind::AudioInput, id);
                                changed = true;
                            }
                        }
                    });
            });

            // Audio Output selector
            let cur_out = devices
                .selection
                .audio_output_id
                .clone()
                .unwrap_or_default();
            let cur_out_name = devices
                .list_by_kind(DeviceKind::AudioOutput)
                .into_iter()
                .find(|d| d.id == cur_out)
                .map(|d| d.name.clone())
                .unwrap_or_else(|| "Tidak ada speaker".into());

            ui.horizontal(|ui| {
                ui.label(rich_medium("Speaker:", 13.0, TEXT_PRIMARY));
                egui::ComboBox::from_id_salt("calls_audio_out_select")
                    .selected_text(cur_out_name)
                    .show_ui(ui, |ui| {
                        let items: Vec<(String, String)> = devices
                            .list_by_kind(DeviceKind::AudioOutput)
                            .into_iter()
                            .map(|d| (d.id.clone(), d.name.clone()))
                            .collect();
                        for (id, name) in items {
                            if ui.selectable_label(cur_out == id, &name).clicked() {
                                devices.select_device(DeviceKind::AudioOutput, id);
                                changed = true;
                            }
                        }
                    });
            });

            // Video Input selector
            let cur_cam = devices
                .selection
                .video_input_id
                .clone()
                .unwrap_or_default();
            let cur_cam_name = devices
                .list_by_kind(DeviceKind::VideoInput)
                .into_iter()
                .find(|d| d.id == cur_cam)
                .map(|d| d.name.clone())
                .unwrap_or_else(|| "Tidak ada kamera".into());

            ui.horizontal(|ui| {
                ui.label(rich_medium("Kamera:", 13.0, TEXT_PRIMARY));
                egui::ComboBox::from_id_salt("calls_video_in_select")
                    .selected_text(cur_cam_name)
                    .show_ui(ui, |ui| {
                        let items: Vec<(String, String)> = devices
                            .list_by_kind(DeviceKind::VideoInput)
                            .into_iter()
                            .map(|d| (d.id.clone(), d.name.clone()))
                            .collect();
                        for (id, name) in items {
                            if ui.selectable_label(cur_cam == id, &name).clicked() {
                                devices.select_device(DeviceKind::VideoInput, id);
                                changed = true;
                            }
                        }
                    });
            });

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .checkbox(&mut audio_cfg.echo_cancellation, "Echo cancellation (AEC)")
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .checkbox(&mut audio_cfg.noise_suppression, "Noise suppression (NS)")
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .checkbox(&mut audio_cfg.auto_gain_control, "Auto gain (AGC)")
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .checkbox(&mut video_cfg.self_preview, "Pratinjau kamera sendiri")
                    .changed()
                {
                    changed = true;
                }
            });

            ui.add_space(6.0);
            ui.label(rich_regular(
                format!(
                    "Pipeline: {} {} Hz · {} {} maks {}p{} · Mikrofon/kamera baru dibuka saat memanggil atau menekan Terima (F10-04).",
                    audio_cfg.backend,
                    audio_cfg.sample_rate_hz,
                    video_cfg.backend,
                    video_cfg.codec,
                    video_cfg.max_height,
                    video_cfg.max_fps
                ),
                11.5,
                TEXT_SECONDARY,
            ));

            if devices.mic_permission == PermissionState::Denied {
                ui.add_space(4.0);
                ui.label(rich_regular(
                    windows_permission_denied_guidance(false),
                    12.0,
                    ACCENT_DANGER,
                ));
            }
            if devices.camera_permission == PermissionState::Denied {
                ui.add_space(4.0);
                ui.label(rich_regular(
                    windows_permission_denied_guidance(true),
                    12.0,
                    ACCENT_DANGER,
                ));
            }
        });

    changed
}
