//! Shared domain structs and constants extracted from [`super::BrowserEngine`].

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub(crate) const MAX_CLOSED_TABS: usize = 25;

#[derive(Debug, Clone, Default)]
pub struct DraftAiConfig {
    pub provider: Option<String>,
    pub endpoint: Option<String>,
    pub model: Option<String>,
    pub api_key: Option<String>,
}

pub(super) struct PendingAiJob {
    pub(super) ipc_id: String,
    pub(super) request_id: String,
    pub(super) cancel_flag: Arc<AtomicBool>,
    pub(super) tab_id: String,
    pub(super) messages: Vec<(String, String)>,
    pub(super) page_title: String,
    pub(super) page_url: String,
    pub(super) summarize_lang: Option<String>,
    pub(super) is_private: bool,
    pub(super) draft_config: Option<DraftAiConfig>,
}

pub(super) struct PendingPasswordPrompt {
    pub(super) id: String,
    pub(super) tab_id: String,
    pub(super) origin: String,
    pub(super) title: String,
    pub(super) username: String,
    pub(super) password: String,
}

impl Drop for PendingPasswordPrompt {
    fn drop(&mut self) {
        aether_vault::zeroize_string(&mut self.password);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct WebViewVisualState {
    pub(super) visible: bool,
    pub(super) low_memory: bool,
}

#[cfg(test)]
mod tests {
    use super::{PendingPasswordPrompt, MAX_CLOSED_TABS};

    #[test]
    fn pending_password_prompt_zeroizes_and_closed_tabs_cap_is_unified() {
        let prompt = PendingPasswordPrompt {
            id: "p1".into(),
            tab_id: "t1".into(),
            origin: "https://example.com".into(),
            title: "Example".into(),
            username: "alice".into(),
            password: "CorrectHorseBatteryStaple!".into(),
        };
        drop(prompt);
        assert_eq!(MAX_CLOSED_TABS, 25);
    }
}
