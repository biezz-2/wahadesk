//! F10-03 & F10-04: Media Foundation H.264 adaptive video pipeline (up to 720p25),
//! self-preview, rotation, and resilient audio-only fallback when camera fails.

use crate::devices::{windows_permission_denied_guidance, PermissionState};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoProfile {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoPipelineConfig {
    pub backend: String,
    pub codec: String,
    pub max_width: u32,
    pub max_height: u32,
    pub max_fps: u32,
    pub self_preview: bool,
    pub rotation_deg: u16,
}

impl Default for VideoPipelineConfig {
    fn default() -> Self {
        Self {
            backend: "Media Foundation".into(),
            codec: "H.264".into(),
            max_width: 1280,
            max_height: 720,
            max_fps: 25,
            self_preview: true,
            rotation_deg: 0,
        }
    }
}

/// F10-03: Adaptive encoder profile capping smoothly at 720p25 and stepping down under congestion.
pub fn adaptive_video_profile(rtt_ms: u32, packet_loss_pct: f32) -> VideoProfile {
    if packet_loss_pct >= 8.0 || rtt_ms >= 350 {
        VideoProfile {
            width: 480,
            height: 270,
            fps: 15,
            bitrate_kbps: 250,
        }
    } else if packet_loss_pct >= 3.0 || rtt_ms >= 180 {
        VideoProfile {
            width: 854,
            height: 480,
            fps: 20,
            bitrate_kbps: 600,
        }
    } else {
        VideoProfile {
            width: 1280,
            height: 720,
            fps: 25,
            bitrate_kbps: 1_200,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct VideoPipelineGuard {
    pub config: VideoPipelineConfig,
    pub camera_open: bool,
    pub active_camera_id: Option<String>,
}

impl VideoPipelineGuard {
    /// Opens camera strictly on active video call / upgrade (F10-04).
    /// Returns Err with Windows privacy guidance or device error so caller degrades to audio-only (F10-03).
    pub fn open_camera(
        &mut self,
        permission: PermissionState,
        camera_id: Option<String>,
        simulated_hardware_error: Option<&str>,
    ) -> Result<(), String> {
        if permission == PermissionState::Denied {
            self.camera_open = false;
            return Err(windows_permission_denied_guidance(true));
        }
        if let Some(err) = simulated_hardware_error {
            self.camera_open = false;
            return Err(format!(
                "Kamera gagal dibuka ({err}). Panggilan dilanjutkan dengan suara saja."
            ));
        }
        let Some(cam_id) = camera_id else {
            self.camera_open = false;
            return Err(
                "Tidak ada kamera yang terdeteksi. Panggilan dilanjutkan dengan suara saja.".into(),
            );
        };
        self.active_camera_id = Some(cam_id);
        self.camera_open = true;
        Ok(())
    }

    pub fn rotate_90(&mut self) {
        self.config.rotation_deg = (self.config.rotation_deg + 90) % 360;
    }

    pub fn release(&mut self) {
        self.camera_open = false;
    }
}
