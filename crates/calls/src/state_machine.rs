//! F10-01, F10-04, F10-07, F10-08: CallBackend contract and deterministic CallStateMachine.
//! Guarantees:
//! - Strictly ONE active call at a time (concurrent call rejected as Busy).
//! - Outgoing lifecycle: Connecting -> Calling -> Ringing -> Active -> Ended.
//! - Incoming lifecycle: Incoming -> Accept/Reject -> Active/Ended.
//! - Audio -> Video upgrade; camera failure degrades to audio-only WITHOUT dropping the call (F10-03).
//! - Network drop -> Reconnecting -> Active (recovery) or Ended(Failed).
//! - Lazy hardware acquisition: mic/camera NEVER open before Accept or CallStart (F10-04).
//! - Privacy (F10-07): muted/archived/locked chats never ring loudly; locked chats hide peer name.
//! - Group calls strictly gated behind `calls_group` flag (F10-08); WAHA Remote disables all calls (D3/D8).

use crate::audio::AudioPipelineGuard;
use crate::devices::DeviceManager;
use crate::video::VideoPipelineGuard;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;
use wahadesk_core::BoxFuture;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CallPhase {
    Idle,
    Connecting,
    Calling,
    Ringing,
    Incoming,
    Active,
    Reconnecting,
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CallDirection {
    Incoming,
    Outgoing,
}

impl CallDirection {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Incoming => "incoming",
            Self::Outgoing => "outgoing",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CallOutcome {
    Completed,
    Missed,
    Rejected,
    Failed,
    Busy,
}

impl CallOutcome {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Missed => "missed",
            Self::Rejected => "rejected",
            Self::Failed => "failed",
            Self::Busy => "busy",
        }
    }
}

/// F10-07: Chat state controlling ring volume & locked-chat caller masking.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatPrivacyFlags {
    pub is_muted: bool,
    pub is_archived: bool,
    pub is_locked: bool,
}

/// Feature flags & engine capability snapshot governing whether a call can be started/accepted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallFeaturePolicy {
    pub calls_audio: bool,
    pub calls_video: bool,
    pub calls_group: bool,
    pub remote_waha: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallSession {
    pub call_id: String,
    pub peer_jid: String,
    pub peer_display_name: String,
    pub direction: CallDirection,
    pub phase: CallPhase,
    pub is_video: bool,
    pub is_group: bool,
    pub muted: bool,
    pub video_enabled: bool,
    pub should_ring_loudly: bool,
    pub is_locked_peer: bool,
    pub started_at: i64,
    pub connected_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub outcome: Option<CallOutcome>,
    pub notice: Option<String>,
    pub minimized_to_strip: bool,
}

/// Immutable summary produced when a call terminates, ready for `0006_calls.sql` persistence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletedCallSummary {
    pub call_id: String,
    pub peer_jid: String,
    pub peer_name: String,
    pub direction: CallDirection,
    pub is_video: bool,
    pub is_group: bool,
    pub started_at: i64,
    pub duration_s: i64,
    pub outcome: CallOutcome,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CallError {
    #[error("Panggilan dinonaktifkan pada mode WAHA Remote.")]
    DisabledInRemoteWaha,
    #[error("Fitur panggilan suara belum diaktifkan di Setelan.")]
    AudioCallsDisabled,
    #[error("Fitur panggilan video belum diaktifkan di Setelan.")]
    VideoCallsDisabled,
    #[error("Panggilan grup masih eksperimental dan belum diaktifkan (calls_group).")]
    GroupCallsDisabled,
    #[error("Sudah ada panggilan aktif (hanya 1 panggilan aktif diperbolehkan).")]
    AlreadyInCall,
    #[error("Tidak ada panggilan aktif saat ini.")]
    NoActiveCall,
    #[error("Transisi status panggilan tidak valid dari {from:?} ke {action}.")]
    InvalidTransition {
        from: CallPhase,
        action: &'static str,
    },
    #[error("{0}")]
    HardwareDenied(String),
}

/// F10-01: Abstract call transport contract implemented by the `whatsapp-rust` VoIP backend (Jalur B)
/// or local test/demo backends.
pub trait CallBackend: Send + Sync {
    fn backend_name(&self) -> &'static str;

    fn dial<'a>(
        &'a self,
        call_id: &'a str,
        peer_jid: &'a str,
        is_video: bool,
        is_group: bool,
    ) -> BoxFuture<'a, Result<(), String>>;

    fn answer<'a>(
        &'a self,
        call_id: &'a str,
        with_video: bool,
    ) -> BoxFuture<'a, Result<(), String>>;

    fn reject<'a>(&'a self, call_id: &'a str) -> BoxFuture<'a, Result<(), String>>;

    fn hangup<'a>(&'a self, call_id: &'a str) -> BoxFuture<'a, Result<(), String>>;

    fn set_muted<'a>(&'a self, call_id: &'a str, muted: bool) -> BoxFuture<'a, Result<(), String>>;

    fn set_video<'a>(
        &'a self,
        call_id: &'a str,
        enabled: bool,
    ) -> BoxFuture<'a, Result<(), String>>;
}

/// Deterministic in-process backend used for unit tests and `--demo` mode.
#[derive(Debug, Default)]
pub struct SimulatedCallBackend;

impl CallBackend for SimulatedCallBackend {
    fn backend_name(&self) -> &'static str {
        "simulated-voip"
    }

    fn dial<'a>(
        &'a self,
        _call_id: &'a str,
        _peer_jid: &'a str,
        _is_video: bool,
        _is_group: bool,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn answer<'a>(
        &'a self,
        _call_id: &'a str,
        _with_video: bool,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn reject<'a>(&'a self, _call_id: &'a str) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn hangup<'a>(&'a self, _call_id: &'a str) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn set_muted<'a>(
        &'a self,
        _call_id: &'a str,
        _muted: bool,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn set_video<'a>(
        &'a self,
        _call_id: &'a str,
        _enabled: bool,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

/// Jalur B (`docs/ADR_F10_CALLS.md`) secondary linked-device adapter for `whatsapp-rust` VoIP.
/// Available when compiled with `--features voip-backend` (or Cargo feature `calls` on `wahadesk-app`).
#[cfg(feature = "voip-backend")]
#[derive(Debug, Default)]
pub struct WhatsappRustCallBackend {
    pub linked_device_ready: bool,
}

#[cfg(feature = "voip-backend")]
impl CallBackend for WhatsappRustCallBackend {
    fn backend_name(&self) -> &'static str {
        "whatsapp-rust-voip-jalur-b"
    }

    fn dial<'a>(
        &'a self,
        _call_id: &'a str,
        _peer_jid: &'a str,
        _is_video: bool,
        _is_group: bool,
    ) -> BoxFuture<'a, Result<(), String>> {
        let ready = self.linked_device_ready;
        Box::pin(async move {
            if !ready {
                return Err(
                    "Perangkat tertaut VoIP whatsapp-rust (Jalur B) belum dipasangkan. Pindai QR panggilan di Setelan > Panggilan.".into(),
                );
            }
            Ok(())
        })
    }

    fn answer<'a>(
        &'a self,
        _call_id: &'a str,
        _with_video: bool,
    ) -> BoxFuture<'a, Result<(), String>> {
        let ready = self.linked_device_ready;
        Box::pin(async move {
            if !ready {
                return Err("Perangkat tertaut VoIP whatsapp-rust belum aktif.".into());
            }
            Ok(())
        })
    }

    fn reject<'a>(&'a self, _call_id: &'a str) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn hangup<'a>(&'a self, _call_id: &'a str) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn set_muted<'a>(
        &'a self,
        _call_id: &'a str,
        _muted: bool,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn set_video<'a>(
        &'a self,
        _call_id: &'a str,
        _enabled: bool,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

/// Core deterministic state machine governing call lifecycle, hardware guards, and privacy rules.
#[derive(Debug, Default)]
pub struct CallStateMachine {
    pub policy: CallFeaturePolicy,
    pub devices: DeviceManager,
    pub audio: AudioPipelineGuard,
    pub video: VideoPipelineGuard,
    pub active_session: Option<CallSession>,
}

impl CallStateMachine {
    pub fn new(policy: CallFeaturePolicy) -> Self {
        Self {
            policy,
            devices: DeviceManager::default(),
            audio: AudioPipelineGuard::default(),
            video: VideoPipelineGuard::default(),
            active_session: None,
        }
    }

    pub fn current_phase(&self) -> CallPhase {
        self.active_session
            .as_ref()
            .map(|s| s.phase)
            .unwrap_or(CallPhase::Idle)
    }

    pub fn has_active_call(&self) -> bool {
        self.active_session.is_some()
    }

    /// Outgoing call: validates flags & single-call invariant, opens mic/camera strictly on dial (F10-04).
    pub fn start_outgoing(
        &mut self,
        peer_jid: impl Into<String>,
        peer_name: impl Into<String>,
        is_video: bool,
        is_group: bool,
        simulated_camera_err: Option<&str>,
    ) -> Result<CallSession, CallError> {
        if self.policy.remote_waha {
            return Err(CallError::DisabledInRemoteWaha);
        }
        if !self.policy.calls_audio {
            return Err(CallError::AudioCallsDisabled);
        }
        if is_video && !self.policy.calls_video {
            return Err(CallError::VideoCallsDisabled);
        }
        if is_group && !self.policy.calls_group {
            return Err(CallError::GroupCallsDisabled);
        }
        if self.active_session.is_some() {
            return Err(CallError::AlreadyInCall);
        }

        // F10-04: Acquire microphone strictly when user initiates outgoing call.
        self.audio
            .open_for_call(
                self.devices.mic_permission,
                self.devices.selection.audio_input_id.clone(),
                self.devices.selection.audio_output_id.clone(),
            )
            .map_err(CallError::HardwareDenied)?;

        let mut video_enabled = false;
        let mut notice = None;
        if is_video {
            match self.video.open_camera(
                self.devices.camera_permission,
                self.devices.selection.video_input_id.clone(),
                simulated_camera_err,
            ) {
                Ok(()) => video_enabled = true,
                Err(msg) => {
                    // F10-03: Camera failure MUST NOT abort the audio call!
                    notice = Some(msg);
                }
            }
        }

        let session = CallSession {
            call_id: format!("call-{}", Uuid::new_v4()),
            peer_jid: peer_jid.into(),
            peer_display_name: peer_name.into(),
            direction: CallDirection::Outgoing,
            phase: CallPhase::Connecting,
            is_video,
            is_group,
            muted: false,
            video_enabled,
            should_ring_loudly: false,
            is_locked_peer: false,
            started_at: Utc::now().timestamp(),
            connected_at: None,
            ended_at: None,
            outcome: None,
            notice,
            minimized_to_strip: false,
        };
        self.active_session = Some(session.clone());
        Ok(session)
    }

    /// Outgoing transition: `Connecting -> Calling`.
    pub fn on_signaling_sent(&mut self) -> Result<CallPhase, CallError> {
        let sess = self
            .active_session
            .as_mut()
            .ok_or(CallError::NoActiveCall)?;
        if sess.phase != CallPhase::Connecting {
            return Err(CallError::InvalidTransition {
                from: sess.phase,
                action: "on_signaling_sent",
            });
        }
        sess.phase = CallPhase::Calling;
        Ok(sess.phase)
    }

    /// Outgoing transition: `Calling -> Ringing`.
    pub fn on_remote_ringing(&mut self) -> Result<CallPhase, CallError> {
        let sess = self
            .active_session
            .as_mut()
            .ok_or(CallError::NoActiveCall)?;
        if sess.phase != CallPhase::Calling {
            return Err(CallError::InvalidTransition {
                from: sess.phase,
                action: "on_remote_ringing",
            });
        }
        sess.phase = CallPhase::Ringing;
        Ok(sess.phase)
    }

    /// Outgoing transition: `Connecting|Calling|Ringing -> Active`.
    pub fn on_remote_accepted(&mut self) -> Result<CallPhase, CallError> {
        let sess = self
            .active_session
            .as_mut()
            .ok_or(CallError::NoActiveCall)?;
        if !matches!(
            sess.phase,
            CallPhase::Connecting | CallPhase::Calling | CallPhase::Ringing
        ) {
            return Err(CallError::InvalidTransition {
                from: sess.phase,
                action: "on_remote_accepted",
            });
        }
        sess.phase = CallPhase::Active;
        sess.connected_at = Some(Utc::now().timestamp());
        Ok(sess.phase)
    }

    /// Incoming call offer: applies F10-07 privacy (silent for muted/archived/locked; masked name for locked)
    /// and strictly keeps mic & camera CLOSED until user clicks Accept (F10-04).
    pub fn receive_incoming(
        &mut self,
        call_id: impl Into<String>,
        peer_jid: impl Into<String>,
        peer_name: impl Into<String>,
        is_video: bool,
        is_group: bool,
        privacy: ChatPrivacyFlags,
    ) -> Result<CallSession, CallError> {
        if self.policy.remote_waha {
            return Err(CallError::DisabledInRemoteWaha);
        }
        if !self.policy.calls_audio {
            return Err(CallError::AudioCallsDisabled);
        }
        if is_group && !self.policy.calls_group {
            return Err(CallError::GroupCallsDisabled);
        }
        if self.active_session.is_some() {
            return Err(CallError::AlreadyInCall);
        }

        // F10-07: Muted, archived, or locked chats never ring loudly; locked chats hide caller name.
        let should_ring_loudly = !(privacy.is_muted || privacy.is_archived || privacy.is_locked);
        let display_name = if privacy.is_locked {
            "Panggilan masuk (Obrolan terkunci)".to_string()
        } else {
            peer_name.into()
        };

        // F10-04: Guarantee audio & camera remain CLOSED until explicit Accept!
        debug_assert!(!self.audio.capture_open);
        debug_assert!(!self.video.camera_open);

        let session = CallSession {
            call_id: call_id.into(),
            peer_jid: peer_jid.into(),
            peer_display_name: display_name,
            direction: CallDirection::Incoming,
            phase: CallPhase::Incoming,
            is_video: is_video && self.policy.calls_video,
            is_group,
            muted: false,
            video_enabled: false,
            should_ring_loudly,
            is_locked_peer: privacy.is_locked,
            started_at: Utc::now().timestamp(),
            connected_at: None,
            ended_at: None,
            outcome: None,
            notice: None,
            minimized_to_strip: false,
        };
        self.active_session = Some(session.clone());
        Ok(session)
    }

    /// Accepts an incoming call and opens microphone (and camera if video) strictly here (F10-04).
    pub fn accept_incoming(
        &mut self,
        with_video: bool,
        simulated_camera_err: Option<&str>,
    ) -> Result<CallSession, CallError> {
        let Some(phase) = self.active_session.as_ref().map(|s| s.phase) else {
            return Err(CallError::NoActiveCall);
        };
        if phase != CallPhase::Incoming {
            return Err(CallError::InvalidTransition {
                from: phase,
                action: "accept_incoming",
            });
        }

        self.audio
            .open_for_call(
                self.devices.mic_permission,
                self.devices.selection.audio_input_id.clone(),
                self.devices.selection.audio_output_id.clone(),
            )
            .map_err(CallError::HardwareDenied)?;

        let want_video = with_video && self.policy.calls_video;
        let mut video_enabled = false;
        let mut notice = None;
        if want_video {
            match self.video.open_camera(
                self.devices.camera_permission,
                self.devices.selection.video_input_id.clone(),
                simulated_camera_err,
            ) {
                Ok(()) => video_enabled = true,
                Err(msg) => notice = Some(msg),
            }
        }

        let sess = self.active_session.as_mut().unwrap();
        sess.phase = CallPhase::Active;
        sess.connected_at = Some(Utc::now().timestamp());
        sess.video_enabled = video_enabled;
        sess.is_video = sess.is_video || video_enabled;
        sess.notice = notice;
        Ok(sess.clone())
    }

    /// Rejects an incoming call without ever opening mic or camera (F10-04).
    pub fn reject_incoming(&mut self) -> Result<CompletedCallSummary, CallError> {
        let Some(phase) = self.active_session.as_ref().map(|s| s.phase) else {
            return Err(CallError::NoActiveCall);
        };
        if phase != CallPhase::Incoming {
            return Err(CallError::InvalidTransition {
                from: phase,
                action: "reject_incoming",
            });
        }
        self.finish_call(CallOutcome::Rejected)
    }

    /// Toggles mute on an active/connecting call.
    pub fn toggle_mute(&mut self) -> Result<bool, CallError> {
        let sess = self
            .active_session
            .as_mut()
            .ok_or(CallError::NoActiveCall)?;
        sess.muted = !sess.muted;
        self.audio.set_muted(sess.muted);
        Ok(sess.muted)
    }

    /// Upgrades voice -> video or disables video mid-call. Camera failure NEVER drops voice (F10-03).
    pub fn set_video_enabled(
        &mut self,
        enabled: bool,
        simulated_camera_err: Option<&str>,
    ) -> Result<bool, CallError> {
        let Some(sess) = self.active_session.as_mut() else {
            return Err(CallError::NoActiveCall);
        };
        if !matches!(sess.phase, CallPhase::Active | CallPhase::Reconnecting) {
            return Err(CallError::InvalidTransition {
                from: sess.phase,
                action: "set_video_enabled",
            });
        }
        if !enabled {
            self.video.release();
            sess.video_enabled = false;
            sess.notice = Some("Kamera dimatikan (mode suara).".into());
            return Ok(false);
        }
        if !self.policy.calls_video {
            return Err(CallError::VideoCallsDisabled);
        }
        match self.video.open_camera(
            self.devices.camera_permission,
            self.devices.selection.video_input_id.clone(),
            simulated_camera_err,
        ) {
            Ok(()) => {
                sess.is_video = true;
                sess.video_enabled = true;
                sess.notice = None;
                Ok(true)
            }
            Err(msg) => {
                // F10-03: Degrade cleanly to audio-only, call stays Active!
                sess.video_enabled = false;
                sess.notice = Some(msg);
                Ok(false)
            }
        }
    }

    /// Network drop recovery: `Active -> Reconnecting`.
    pub fn on_network_drop(&mut self) -> Result<CallPhase, CallError> {
        let sess = self
            .active_session
            .as_mut()
            .ok_or(CallError::NoActiveCall)?;
        if sess.phase != CallPhase::Active {
            return Err(CallError::InvalidTransition {
                from: sess.phase,
                action: "on_network_drop",
            });
        }
        sess.phase = CallPhase::Reconnecting;
        sess.notice = Some("Jaringan terputus. Menyambungkan ulang panggilan...".into());
        Ok(sess.phase)
    }

    /// Network restored: `Reconnecting -> Active`.
    pub fn on_network_restored(&mut self) -> Result<CallPhase, CallError> {
        let sess = self
            .active_session
            .as_mut()
            .ok_or(CallError::NoActiveCall)?;
        if sess.phase != CallPhase::Reconnecting {
            return Err(CallError::InvalidTransition {
                from: sess.phase,
                action: "on_network_restored",
            });
        }
        sess.phase = CallPhase::Active;
        sess.notice = Some("Koneksi pulih.".into());
        Ok(sess.phase)
    }

    /// Unplugging a device mid-call seamlessly switches to fallback without dropping the call (F10-02).
    pub fn on_device_unplugged(&mut self, device_id: &str) -> Option<String> {
        let notice = self.devices.handle_device_unplugged(device_id)?;
        self.audio.active_input_id = self.devices.selection.audio_input_id.clone();
        self.audio.active_output_id = self.devices.selection.audio_output_id.clone();
        if let Some(sess) = self.active_session.as_mut() {
            sess.notice = Some(notice.clone());
        }
        Some(notice)
    }

    /// Terminates the active call and releases all audio/video capture resources cleanly.
    pub fn hangup(&mut self) -> Result<CompletedCallSummary, CallError> {
        let Some(sess) = self.active_session.as_ref() else {
            return Err(CallError::NoActiveCall);
        };
        let outcome = match (sess.direction, sess.phase) {
            (_, CallPhase::Active) => CallOutcome::Completed,
            (_, CallPhase::Incoming) => CallOutcome::Rejected,
            (_, CallPhase::Connecting | CallPhase::Calling | CallPhase::Ringing) => {
                CallOutcome::Missed
            }
            (_, CallPhase::Reconnecting) => CallOutcome::Failed,
            (_, CallPhase::Ended | CallPhase::Idle) => CallOutcome::Completed,
        };
        self.finish_call(outcome)
    }

    pub fn finish_call(&mut self, outcome: CallOutcome) -> Result<CompletedCallSummary, CallError> {
        let mut sess = self.active_session.take().ok_or(CallError::NoActiveCall)?;
        let now = Utc::now().timestamp();
        sess.phase = CallPhase::Ended;
        sess.ended_at = Some(now);
        sess.outcome = Some(outcome);

        // Always release mic & camera handles cleanly (Gerbang F10: zero leaked resources).
        self.audio.release();
        self.video.release();

        let duration_s = sess.connected_at.map(|c| (now - c).max(0)).unwrap_or(0);

        Ok(CompletedCallSummary {
            call_id: sess.call_id,
            peer_jid: sess.peer_jid,
            peer_name: sess.peer_display_name,
            direction: sess.direction,
            is_video: sess.is_video,
            is_group: sess.is_group,
            started_at: sess.started_at,
            duration_s,
            outcome,
        })
    }
}
