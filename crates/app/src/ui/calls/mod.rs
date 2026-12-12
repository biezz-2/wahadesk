pub mod call_window;
pub mod devices;
pub mod history;
pub mod incoming;

use wahadesk_calls::{CallFeaturePolicy, CallStateMachine};
use wahadesk_storage::CallRecord;

/// UI state container for Fase F10 (L22 Call History, L23 Incoming Dialog,
/// L24/L25 Active Voice & Video Windows, Floating Mini Strip, and Device Settings).
pub struct CallsUiState {
    pub machine: CallStateMachine,
    pub history: Vec<CallRecord>,
    pub selected_idx: Option<usize>,
    pub search_query: String,
    pub devices_popover_open: bool,
    pub dial_dialog_open: bool,
    pub dial_peer_jid: String,
    pub dial_peer_name: String,
}

impl Default for CallsUiState {
    fn default() -> Self {
        Self {
            machine: CallStateMachine::new(CallFeaturePolicy::default()),
            history: Vec::new(),
            selected_idx: None,
            search_query: String::new(),
            devices_popover_open: false,
            dial_dialog_open: false,
            dial_peer_jid: String::new(),
            dial_peer_name: String::new(),
        }
    }
}

impl CallsUiState {
    pub fn format_duration(secs: i64) -> String {
        let s = secs.max(0);
        let mins = s / 60;
        let rem = s % 60;
        format!("{mins:02}:{rem:02}")
    }
}
