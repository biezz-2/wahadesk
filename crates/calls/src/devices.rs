//! F10-02, F10-03, F10-04: Audio/video device listing, selection, hot-unplug fallback,
//! and explicit Windows privacy permission handling.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceKind {
    AudioInput,
    AudioOutput,
    VideoInput,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaDevice {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub is_default: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceSelection {
    pub audio_input_id: Option<String>,
    pub audio_output_id: Option<String>,
    pub video_input_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PermissionState {
    Unknown,
    Granted,
    Denied,
}

/// F10-04: Clear localized explanation when Windows blocks microphone or camera access.
pub fn windows_permission_denied_guidance(is_camera: bool) -> String {
    if is_camera {
        "Izin kamera ditolak oleh Windows. Buka Pengaturan Windows > Privasi & keamanan > Kamera, lalu aktifkan akses kamera untuk aplikasi desktop (WahaDesk). Panggilan suara tetap dapat dilanjutkan.".to_string()
    } else {
        "Izin mikrofon ditolak oleh Windows. Buka Pengaturan Windows > Privasi & keamanan > Mikrofon, lalu aktifkan akses mikrofon untuk aplikasi desktop (WahaDesk).".to_string()
    }
}

/// Manages audio/video hardware endpoints and performs seamless fallback when an active
/// headset, microphone, or webcam is unplugged mid-call (F10-02, F10-03).
#[derive(Debug, Clone)]
pub struct DeviceManager {
    pub devices: Vec<MediaDevice>,
    pub selection: DeviceSelection,
    pub mic_permission: PermissionState,
    pub camera_permission: PermissionState,
}

impl Default for DeviceManager {
    fn default() -> Self {
        let defaults = vec![
            MediaDevice {
                id: "wasapi-in-default".into(),
                name: "Mikrofon Default Windows (WASAPI)".into(),
                kind: DeviceKind::AudioInput,
                is_default: true,
            },
            MediaDevice {
                id: "wasapi-out-default".into(),
                name: "Speaker Default Windows (WASAPI)".into(),
                kind: DeviceKind::AudioOutput,
                is_default: true,
            },
            MediaDevice {
                id: "mf-cam-default".into(),
                name: "Kamera Default Windows (Media Foundation)".into(),
                kind: DeviceKind::VideoInput,
                is_default: true,
            },
        ];
        Self {
            selection: DeviceSelection {
                audio_input_id: Some("wasapi-in-default".into()),
                audio_output_id: Some("wasapi-out-default".into()),
                video_input_id: Some("mf-cam-default".into()),
            },
            devices: defaults,
            mic_permission: PermissionState::Granted,
            camera_permission: PermissionState::Granted,
        }
    }
}

impl DeviceManager {
    pub fn list_by_kind(&self, kind: DeviceKind) -> Vec<&MediaDevice> {
        self.devices.iter().filter(|d| d.kind == kind).collect()
    }

    pub fn select_device(&mut self, kind: DeviceKind, device_id: impl Into<String>) -> bool {
        let id = device_id.into();
        if !self.devices.iter().any(|d| d.kind == kind && d.id == id) {
            return false;
        }
        match kind {
            DeviceKind::AudioInput => self.selection.audio_input_id = Some(id),
            DeviceKind::AudioOutput => self.selection.audio_output_id = Some(id),
            DeviceKind::VideoInput => self.selection.video_input_id = Some(id),
        }
        true
    }

    /// F10-02: Removes an unplugged device and seamlessly falls back to the system default
    /// of the same kind without interrupting an active call. Returns a human notice if fallback occurred.
    pub fn handle_device_unplugged(&mut self, removed_id: &str) -> Option<String> {
        let removed_kind = self
            .devices
            .iter()
            .find(|d| d.id == removed_id)
            .map(|d| d.kind)?;
        self.devices.retain(|d| d.id != removed_id);

        let fallback = self
            .devices
            .iter()
            .find(|d| d.kind == removed_kind && d.is_default)
            .or_else(|| self.devices.iter().find(|d| d.kind == removed_kind))
            .cloned();

        let was_selected = match removed_kind {
            DeviceKind::AudioInput => self.selection.audio_input_id.as_deref() == Some(removed_id),
            DeviceKind::AudioOutput => {
                self.selection.audio_output_id.as_deref() == Some(removed_id)
            }
            DeviceKind::VideoInput => self.selection.video_input_id.as_deref() == Some(removed_id),
        };
        if !was_selected {
            return None;
        }

        let new_id = fallback.as_ref().map(|d| d.id.clone());
        let new_name = fallback
            .as_ref()
            .map(|d| d.name.as_str())
            .unwrap_or("tidak tersedia");

        match removed_kind {
            DeviceKind::AudioInput => self.selection.audio_input_id = new_id,
            DeviceKind::AudioOutput => self.selection.audio_output_id = new_id,
            DeviceKind::VideoInput => self.selection.video_input_id = new_id,
        }

        Some(format!(
            "Perangkat dicabut; otomatis beralih ke: {new_name}."
        ))
    }
}
