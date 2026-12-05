use aether_core::importer::ImportedBrowserData;
use aether_core::models::{
    AppUpdateState, CertificateSummary, DownloadItem, SystemMetrics,
};
use aether_shield::FilterListStatus;
use aether_tunnel::TunnelStatus;
use serde_json::Value;
use std::path::PathBuf;

#[derive(Debug)]
pub enum UserEvent {
    StartupInit,
    IpcRequest(String),
    ResolveIpc {
        id: String,
        ok: bool,
        payload: Value,
    },
    EmitEvent {
        channel: String,
        payload: Value,
    },
    FocusChromeUi,
    TabWebViewFocused(String),
    ShortcutTriggered(String),
    OpenNewTab {
        url: String,
        source_tab_id: String,
        activate: bool,
    },
    TabTitleChanged {
        tab_id: String,
        title: String,
    },
    TabNavigated {
        tab_id: String,
        url: String,
    },
    TabLoadingChanged {
        tab_id: String,
        loading: bool,
    },
    TabHistoryChanged {
        tab_id: String,
        can_go_back: bool,
        can_go_forward: bool,
    },
    TabFaviconChanged {
        tab_id: String,
        favicon: String,
    },
    TabAudibleChanged {
        tab_id: String,
        is_audible: bool,
    },
    HtmlFullScreenChanged {
        tab_id: String,
        is_fullscreen: bool,
    },
    FindInPageResult {
        tab_id: String,
        active_match_ordinal: u32,
        matches: u32,
    },
    DownloadUpdated {
        item: DownloadItem,
        tab_id: String,
        is_private: bool,
    },
    StatusBarTextChanged(String),
    TranslateDomExtracted {
        tab_id: String,
        target_lang: String,
        ipc_id: String,
        texts: Vec<String>,
    },
    TranslateDomExtractFailed {
        tab_id: String,
        ipc_id: String,
    },
    TranslateBatchReady {
        tab_id: String,
        target_lang: String,
        ipc_id: String,
        translated: Result<Vec<String>, String>,
    },
    ShieldStatsChanged,
    ShieldBlockedRequest {
        tab_id: String,
        url: String,
        resource_type: String,
        category: String,
        rule_matched: String,
        timestamp: u64,
    },
    FilterListsUpdated {
        rules: Vec<String>,
        statuses: Vec<FilterListStatus>,
        any_changed: bool,
        ipc_id: Option<String>,
    },
    NativeContextAction {
        tab_id: String,
        action: String,
        payload: String,
    },
    SelectionToolbarAction {
        tab_id: String,
        action: String,
        text: String,
    },
    SelectionTranslationReady {
        tab_id: String,
        translated: String,
    },
    PasswordFormSubmitted {
        tab_id: String,
        origin: String,
        title: String,
        username: String,
        password: String,
    },
    PasswordFormDetected {
        tab_id: String,
        origin: String,
        focused: bool,
    },
    FlushCoalesced,
    TickTelemetry,
    TickHibernation,

    // Wave 2B native engine events
    RequestExit,
    MetricsReady(SystemMetrics),
    SaveImageFinished {
        ipc_id: String,
        tab_id: String,
        url: String,
        result: Result<(PathBuf, u64), String>,
    },
    AiPageContextReady {
        ipc_id: String,
        messages: Vec<(String, String)>,
        page_title: String,
        page_url: String,
        page_text: String,
        summarize_lang: Option<String>,
    },
    PermissionPromptRequested {
        request_id: String,
        tab_id: String,
        origin: String,
        permission: String,
    },
    AppUpdateStateChanged(AppUpdateState),
    TunnelStatusChanged(TunnelStatus),
    ThemeChanged(String),
    TabSuspendCompleted {
        tab_id: String,
        succeeded: bool,
    },
    TabCertificateUpdated {
        tab_id: String,
        url: String,
        certificate: CertificateSummary,
    },
    TabNavigationError {
        tab_id: String,
        url: String,
        kind: String,
        code: String,
    },
    TabMediaStateChanged {
        tab_id: String,
        is_pip: bool,
    },
    TabScrollYChanged {
        tab_id: String,
        scroll_y: u32,
    },
    ImporterFinished {
        ipc_id: String,
        browser_id: String,
        result: ImportedBrowserData,
    },
    QuitApp,
}
