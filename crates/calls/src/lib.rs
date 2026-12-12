pub mod audio;
pub mod devices;
pub mod state_machine;
pub mod video;

pub use audio::{AudioPipelineConfig, AudioPipelineGuard};
pub use devices::{
    windows_permission_denied_guidance, DeviceKind, DeviceManager, DeviceSelection, MediaDevice,
    PermissionState,
};
#[cfg(feature = "voip-backend")]
pub use state_machine::WhatsappRustCallBackend;
pub use state_machine::{
    CallBackend, CallDirection, CallError, CallFeaturePolicy, CallOutcome, CallPhase, CallSession,
    CallStateMachine, ChatPrivacyFlags, CompletedCallSummary, SimulatedCallBackend,
};
pub use video::{adaptive_video_profile, VideoPipelineConfig, VideoPipelineGuard, VideoProfile};

#[cfg(test)]
mod tests {
    use super::*;

    fn full_policy() -> CallFeaturePolicy {
        CallFeaturePolicy {
            calls_audio: true,
            calls_video: true,
            calls_group: false,
            remote_waha: false,
        }
    }

    #[test]
    fn f10_01_outgoing_lifecycle_and_single_active_call_invariant() {
        let mut sm = CallStateMachine::new(full_policy());
        assert_eq!(sm.current_phase(), CallPhase::Idle);
        assert!(!sm.audio.capture_open);

        let s = sm
            .start_outgoing(
                "6280000000101@s.whatsapp.net",
                "Joko Contoh",
                false,
                false,
                None,
            )
            .unwrap();
        assert_eq!(s.phase, CallPhase::Connecting);
        assert!(sm.audio.capture_open);
        assert!(!sm.video.camera_open);

        // Concurrent outgoing or incoming call MUST be rejected (strictly 1 active call)
        assert_eq!(
            sm.start_outgoing("6280000000202@s.whatsapp.net", "Siti", false, false, None)
                .unwrap_err(),
            CallError::AlreadyInCall
        );
        assert_eq!(
            sm.receive_incoming(
                "in-2",
                "6280000000202@s.whatsapp.net",
                "Siti",
                false,
                false,
                ChatPrivacyFlags::default()
            )
            .unwrap_err(),
            CallError::AlreadyInCall
        );

        assert_eq!(sm.on_signaling_sent().unwrap(), CallPhase::Calling);
        assert_eq!(sm.on_remote_ringing().unwrap(), CallPhase::Ringing);
        assert_eq!(sm.on_remote_accepted().unwrap(), CallPhase::Active);

        // Mute toggle works cleanly
        assert!(sm.toggle_mute().unwrap());
        assert!(sm.audio.muted);
        assert!(!sm.toggle_mute().unwrap());

        // Hangup cleans up all state & releases mic
        let summary = sm.hangup().unwrap();
        assert_eq!(summary.outcome, CallOutcome::Completed);
        assert_eq!(sm.current_phase(), CallPhase::Idle);
        assert!(!sm.audio.capture_open);
        assert!(!sm.video.camera_open);
    }

    #[test]
    fn f10_04_incoming_never_opens_mic_or_camera_before_accept_and_reject_stays_closed() {
        let mut sm = CallStateMachine::new(full_policy());
        let offer = sm
            .receive_incoming(
                "wa-in-1",
                "6280000000101@s.whatsapp.net",
                "Joko Contoh",
                true,
                false,
                ChatPrivacyFlags::default(),
            )
            .unwrap();
        assert_eq!(offer.phase, CallPhase::Incoming);
        assert!(offer.should_ring_loudly);
        // F10-04: Mic & camera strictly closed while ringing!
        assert!(!sm.audio.capture_open);
        assert!(!sm.video.camera_open);

        // Reject leaves hardware closed and records Rejected
        let rej = sm.reject_incoming().unwrap();
        assert_eq!(rej.outcome, CallOutcome::Rejected);
        assert!(!sm.audio.capture_open);
        assert!(!sm.video.camera_open);

        // Denied Windows mic permission returns clear Indonesian guidance
        sm.devices.mic_permission = PermissionState::Denied;
        sm.receive_incoming(
            "wa-in-2",
            "6280000000101@s.whatsapp.net",
            "Budi",
            false,
            false,
            ChatPrivacyFlags::default(),
        )
        .unwrap();
        let err = sm.accept_incoming(false, None).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("Pengaturan Windows") && msg.contains("Mikrofon"));
        assert!(!sm.audio.capture_open);
    }

    #[test]
    fn f10_03_voice_to_video_upgrade_and_camera_failure_keeps_voice_alive() {
        let mut sm = CallStateMachine::new(full_policy());
        sm.start_outgoing("6280000000101@s.whatsapp.net", "Budi", false, false, None)
            .unwrap();
        sm.on_remote_accepted().unwrap();

        // Camera hardware failure during upgrade MUST NOT drop voice call!
        let upgraded = sm
            .set_video_enabled(true, Some("Camera busy by another app"))
            .unwrap();
        assert!(!upgraded);
        assert_eq!(sm.current_phase(), CallPhase::Active);
        assert!(sm.audio.capture_open);
        assert!(!sm.video.camera_open);
        assert!(sm
            .active_session
            .as_ref()
            .unwrap()
            .notice
            .as_deref()
            .unwrap_or("")
            .contains("suara saja"));

        // Retry with healthy camera succeeds & adaptive profile caps at 720p25
        assert!(sm.set_video_enabled(true, None).unwrap());
        assert!(sm.video.camera_open);
        let best = adaptive_video_profile(45, 0.2);
        assert_eq!((best.width, best.height, best.fps), (1280, 720, 25));
        let degraded = adaptive_video_profile(400, 10.0);
        assert!(degraded.height < 720 && degraded.fps <= 15);

        sm.hangup().unwrap();
        assert!(!sm.video.camera_open);
    }

    #[test]
    fn f10_02_device_unplug_falls_back_and_network_drop_recovers_without_dropping_call() {
        let mut sm = CallStateMachine::new(full_policy());
        sm.devices.devices.push(MediaDevice {
            id: "usb-headset-1".into(),
            name: "USB Headset".into(),
            kind: DeviceKind::AudioInput,
            is_default: false,
        });
        assert!(sm
            .devices
            .select_device(DeviceKind::AudioInput, "usb-headset-1"));

        sm.start_outgoing("6280000000101@s.whatsapp.net", "Budi", false, false, None)
            .unwrap();
        sm.on_remote_accepted().unwrap();

        // Unplugging USB headset falls back cleanly to default WASAPI mic without ending call
        let notice = sm.on_device_unplugged("usb-headset-1").unwrap();
        assert!(notice.contains("WASAPI"));
        assert_eq!(
            sm.devices.selection.audio_input_id.as_deref(),
            Some("wasapi-in-default")
        );
        assert_eq!(sm.current_phase(), CallPhase::Active);

        // Network drop -> Reconnecting -> Active recovery
        assert_eq!(sm.on_network_drop().unwrap(), CallPhase::Reconnecting);
        assert_eq!(sm.on_network_restored().unwrap(), CallPhase::Active);

        // 10 consecutive start/hangup cycles leak zero state (F10-S1 / Gerbang F10)
        sm.hangup().unwrap();
        for i in 0..10 {
            sm.start_outgoing(
                format!("62800000001{:02}@s.whatsapp.net", i),
                "Nomor Uji",
                i % 2 == 0,
                false,
                None,
            )
            .unwrap();
            sm.on_remote_accepted().unwrap();
            let s = sm.hangup().unwrap();
            assert_eq!(s.outcome, CallOutcome::Completed);
            assert!(!sm.audio.capture_open);
            assert!(!sm.video.camera_open);
        }
    }

    #[test]
    fn f10_07_f10_08_privacy_locked_muted_archived_group_and_remote_waha_guards() {
        // 1) Locked chat hides name AND silences loud ring
        let mut sm = CallStateMachine::new(full_policy());
        let locked_offer = sm
            .receive_incoming(
                "wa-lock-1",
                "6280000000999@s.whatsapp.net",
                "Kontak Rahasia",
                false,
                false,
                ChatPrivacyFlags {
                    is_muted: false,
                    is_archived: false,
                    is_locked: true,
                },
            )
            .unwrap();
        assert!(!locked_offer.should_ring_loudly);
        assert!(!locked_offer.peer_display_name.contains("Kontak Rahasia"));
        assert!(locked_offer.peer_display_name.contains("terkunci"));
        sm.reject_incoming().unwrap();

        // 2) Muted or archived chat never rings loudly
        let muted_offer = sm
            .receive_incoming(
                "wa-mute-1",
                "6280000000102@s.whatsapp.net",
                "Grup Ramai",
                false,
                false,
                ChatPrivacyFlags {
                    is_muted: true,
                    is_archived: false,
                    is_locked: false,
                },
            )
            .unwrap();
        assert!(!muted_offer.should_ring_loudly);
        sm.reject_incoming().unwrap();

        // 3) Group call denied unless calls_group == true (F10-08)
        assert_eq!(
            sm.start_outgoing("120363000001@g.us", "Tim Produk", false, true, None)
                .unwrap_err(),
            CallError::GroupCallsDisabled
        );

        // 4) WAHA Remote mode strictly disables all calls (D3/D8)
        let mut remote_sm = CallStateMachine::new(CallFeaturePolicy {
            calls_audio: true,
            calls_video: true,
            calls_group: true,
            remote_waha: true,
        });
        assert_eq!(
            remote_sm
                .start_outgoing("6280000000101@s.whatsapp.net", "Budi", false, false, None)
                .unwrap_err(),
            CallError::DisabledInRemoteWaha
        );
    }
}
