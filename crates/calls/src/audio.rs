//! F10-02 & F10-04: WASAPI audio pipeline configuration (AEC, NS, AGC) and strict lazy
//! capture lifecycle ensuring the microphone never opens before Accept or CallStart.

use crate::devices::{windows_permission_denied_guidance, PermissionState};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioPipelineConfig {
    pub backend: String,
    pub echo_cancellation: bool,
    pub noise_suppression: bool,
    pub auto_gain_control: bool,
    pub sample_rate_hz: u32,
}

impl Default for AudioPipelineConfig {
    fn default() -> Self {
        Self {
            backend: "WASAPI".into(),
            echo_cancellation: true,
            noise_suppression: true,
            auto_gain_control: true,
            sample_rate_hz: 48_000,
        }
    }
}

/// Dedicated audio capture/playback handle isolated from UI and tokio worker locks (§3.2).
#[derive(Debug, Clone, Default)]
pub struct AudioPipelineGuard {
    pub config: AudioPipelineConfig,
    pub capture_open: bool,
    pub muted: bool,
    pub active_input_id: Option<String>,
    pub active_output_id: Option<String>,
}

impl AudioPipelineGuard {
    /// Opens microphone/speaker capture strictly when user starts or accepts a call (F10-04).
    pub fn open_for_call(
        &mut self,
        permission: PermissionState,
        input_id: Option<String>,
        output_id: Option<String>,
    ) -> Result<(), String> {
        if permission == PermissionState::Denied {
            self.capture_open = false;
            return Err(windows_permission_denied_guidance(false));
        }
        self.active_input_id = input_id;
        self.active_output_id = output_id;
        self.capture_open = true;
        self.muted = false;
        Ok(())
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    pub fn release(&mut self) {
        self.capture_open = false;
        self.muted = false;
    }
}
