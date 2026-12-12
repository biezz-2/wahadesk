pub mod approval;
pub mod panel;
pub mod settings;
pub mod tool_card;
pub mod writing_help;

use wahadesk_assistant::{ApprovalRequest, ProviderConfig, ProviderKind, SecurityPolicyEngine};
use wahadesk_storage::AiAuditRecord;

#[derive(Debug, Clone)]
pub struct UiAssistantToolCard {
    pub tool_name: String,
    pub summary: String,
    pub is_error: bool,
}

#[derive(Debug, Clone)]
pub struct UiAssistantMessage {
    pub is_user: bool,
    pub text: String,
    pub tool_cards: Vec<UiAssistantToolCard>,
}

#[derive(Debug, Clone)]
pub struct UiAssistantSession {
    pub id: String,
    pub title: String,
    pub messages: Vec<UiAssistantMessage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssistantSettingsSubtab {
    Provider,
    Tools,
    PrivacyAndAudit,
}

pub struct AssistantUiState {
    pub subtab: AssistantSettingsSubtab,
    pub policy: SecurityPolicyEngine,
    pub provider_cfg: ProviderConfig,
    pub provider_api_key_draft: String,
    pub provider_test_status: Option<String>,
    pub provider_consent_accepted: bool,
    pub sessions: Vec<UiAssistantSession>,
    pub active_session_idx: usize,
    pub input_draft: String,
    pub streaming_in_flight: bool,
    pub pending_approvals: Vec<ApprovalRequest>,
    pub focused_approval_id: Option<String>,
    pub editing_approval_body: Option<(String, String)>,
    pub audit_log: Vec<AiAuditRecord>,
    pub writing_help_open: bool,
    pub writing_help_result: Option<String>,
    pub mcp_running_addr: Option<String>,
    pub mcp_token_preview: Option<String>,
}

impl Default for AssistantUiState {
    fn default() -> Self {
        Self {
            subtab: AssistantSettingsSubtab::Provider,
            policy: SecurityPolicyEngine::default(),
            provider_cfg: ProviderConfig {
                id: "default-provider".into(),
                name: "Penyedia Utama".into(),
                kind: ProviderKind::OpenAi,
                base_url: "https://api.openai.com/v1".into(),
                model: "gpt-4o-mini".into(),
                secret_ref: "wahadesk-ai-default".into(),
                max_tokens: Some(1024),
                timeout_secs: 45,
                consented_at: None,
            },
            provider_api_key_draft: String::new(),
            provider_test_status: None,
            provider_consent_accepted: false,
            sessions: vec![UiAssistantSession {
                id: "sess-1".into(),
                title: "Sesi Baru".into(),
                messages: Vec::new(),
            }],
            active_session_idx: 0,
            input_draft: String::new(),
            streaming_in_flight: false,
            pending_approvals: Vec::new(),
            focused_approval_id: None,
            editing_approval_body: None,
            audit_log: Vec::new(),
            writing_help_open: false,
            writing_help_result: None,
            mcp_running_addr: None,
            mcp_token_preview: None,
        }
    }
}
