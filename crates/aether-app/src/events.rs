use aether_core::importer::ImportedBrowserData;
use aether_core::models::{
    AppUpdateState, CertificateSummary, DownloadItem, ExtensionsManifest, InstalledExtension,
    ShieldStats, SystemMetrics,
};
use aether_shield::FilterListStatus;
use aether_tunnel::TunnelStatus;
use serde_json::Value;
use std::path::PathBuf;
use tao::window::WindowId;

#[derive(Debug)]
pub enum UserEvent {
    StartupInit,
    IpcRequest {
        window_id: WindowId,
        raw: String,
    },
    ResolveIpc {
        id: String,
        ok: bool,
        payload: Value,
    },
    EmitEvent {
        window_id: WindowId,
        channel: String,
        payload: Value,
    },
    ChromeWebViewFocused(WindowId),
    ChromeScaleChanged(WindowId),
    RestoreWindowFocus(WindowId),
    ChromeProcessFailed {
        window_id: WindowId,
        code: String,
    },
    ShowWindowFallback(WindowId),
    CreateWindow {
        payload: crate::browser::DetachedWindowPayload,
        source_window_id: Option<WindowId>,
    },
    ExternalLaunch {
        urls: Vec<String>,
        new_window: bool,
        focus: bool,
        pwa_id: Option<String>,
        workspace_id: Option<String>,
    },
    StartWindowDrag {
        window_id: WindowId,
        tab_id: Option<String>,
    },
    TabWebViewFocused(String),
    ShortcutTriggered {
        window_id: Option<WindowId>,
        shortcut_id: String,
    },
    OpenNewTab {
        url: String,
        source_tab_id: String,
        activate: bool,
    },
    OpenOAuthPopup {
        request_id: String,
        source_tab_id: String,
        url: String,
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
    DownloadSaveAsChosen {
        request_id: String,
        chosen: Option<PathBuf>,
    },
    StatusBarTextChanged {
        tab_id: String,
        text: String,
    },
    TabZoomChanged {
        tab_id: String,
        zoom_factor: f64,
    },
    ForgetfulOriginBurnCompleted {
        burn_id: String,
        partition: String,
        origin: String,
        ok: bool,
    },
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
    PageTranslateExtracted {
        tab_id: String,
        job_id: String,
        nav_epoch: u64,
        payload: Result<crate::webview2_hooks::PageTranslateExtractPayload, String>,
    },
    PageTranslateChunkReady {
        tab_id: String,
        job_id: String,
        nav_epoch: u64,
        items: Vec<crate::webview2_hooks::PageTranslateApplyItem>,
        lang_counts: std::collections::HashMap<String, usize>,
        provider: String,
        translated_count: usize,
        failed_count: usize,
        first_error: Option<crate::translator::TranslateError>,
        is_incremental: bool,
    },
    PageTranslateJobFinished {
        tab_id: String,
        job_id: String,
        nav_epoch: u64,
        skipped_count: usize,
        is_incremental: bool,
        same_language_detected: Option<String>,
    },
    PageTranslatePostSettleScan {
        tab_id: String,
        job_id: String,
        nav_epoch: u64,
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
        cosmetic_js: Option<String>,
        total_rules: usize,
        lists: Vec<FilterListStatus>,
        stats: ShieldStats,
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
    SelectionTranslateRequested {
        tab_id: String,
        request_id: String,
        text: String,
        source_lang: String,
        target_lang: Option<String>,
        origin: String,
        truncated: bool,
    },
    SelectionTranslationResult {
        tab_id: String,
        request_id: String,
        result: Result<crate::translator::TranslateResult, crate::translator::TranslateError>,
        target_lang: String,
        truncated: bool,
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
    RequestExit(WindowId),
    MetricsReady {
        window_id: WindowId,
        metrics: SystemMetrics,
    },
    SaveImageFinished {
        ipc_id: String,
        tab_id: String,
        url: String,
        result: Result<(PathBuf, u64, Option<String>), String>,
    },
    AiPageContextReady {
        ipc_id: String,
        request_id: String,
        cancel_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
        messages: Vec<(String, String)>,
        page_title: String,
        page_url: String,
        page_text: String,
        summarize_lang: Option<String>,
        is_private: bool,
        draft_config: Option<crate::browser::DraftAiConfig>,
    },
    PermissionPromptRequested {
        request_id: String,
        tab_id: String,
        origin: String,
        permission: String,
        protocol_scheme: Option<String>,
        target_app_name: Option<String>,
    },
    AppUpdateStateChanged(AppUpdateState),
    TunnelStatusChanged(TunnelStatus),
    VaultStatusUpdated(aether_core::models::VaultStatus),
    SettingsUpdatedBroadcast {
        source_window_id: Option<WindowId>,
        settings: Box<aether_core::models::BrowserSettings>,
    },
    WorkspacesUpdatedBroadcast {
        source_window_id: Option<WindowId>,
        workspaces: Vec<aether_core::models::Workspace>,
        deleted_workspace_id: Option<String>,
    },
    TabGroupsUpdatedBroadcast {
        source_window_id: Option<WindowId>,
        tab_groups: Vec<aether_core::models::TabGroup>,
        deleted_group_id: Option<String>,
    },
    BroadcastEvent {
        source_window_id: Option<WindowId>,
        channel: String,
        payload: Value,
    },
    ExtensionsUpdatedBroadcast {
        source_window_id: Option<WindowId>,
        manifest: ExtensionsManifest,
        action: String,
        ext_id: Option<String>,
        enabled: Option<bool>,
    },
    PilotStateReloadBroadcast {
        source_window_id: Option<WindowId>,
        kind: String,
    },
    LiveFoldersUpdated {
        items_by_folder:
            std::collections::HashMap<String, Vec<aether_core::models::LiveFolderItem>>,
        polled_at_by_folder: std::collections::HashMap<String, u64>,
        ipc_id: Option<String>,
    },
    VoiceEvent {
        channel: String,
        payload: Value,
    },
    WorkspaceUnlockCompleted {
        ipc_id: String,
        workspace_id: String,
        result: Result<String, String>,
    },
    ClearBrowsingDataBroadcast {
        source_window_id: Option<WindowId>,
        target_partition: Option<String>,
        wipe: crate::browser::PendingPartitionWipe,
        cleared_downloads: bool,
        download_cutoff: Option<u64>,
    },
    ThemeChanged {
        window_id: WindowId,
        theme: String,
    },
    TabSuspendCompleted {
        tab_id: String,
        succeeded: bool,
    },
    DetachTabToWindow {
        source_window_id: WindowId,
        tab_id: String,
        screen_x: Option<i32>,
        screen_y: Option<i32>,
        width: Option<u32>,
        height: Option<u32>,
    },
    DragTabHover {
        source_window_id: WindowId,
        active: bool,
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
    TabWindowCloseRequested(String),
    TabProcessFailed {
        tab_id: String,
        code: String,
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
    ExtensionInstalled {
        window_id: Option<WindowId>,
        ipc_id: String,
        extension: InstalledExtension,
        manifest: ExtensionsManifest,
        include_canceled: bool,
    },
    TabThumbnailCaptured {
        window_id: WindowId,
        tab_id: String,
        png_bytes: Vec<u8>,
    },
    InlineAutofillRequested {
        window_id: WindowId,
        tab_id: String,
        origin: String,
        kind: String,
        anchor_rect: Option<crate::webview2_hooks::ipc_bridge::InlineAutofillAnchorRect>,
    },
    ExtensionRegisteredInProfile {
        ext_id: String,
        profile_key: String,
        chromium_id: String,
    },
    OpenCommandPalette {
        window_id: Option<WindowId>,
    },
    ZapperElementSelected {
        tab_id: String,
        selector: String,
        stopped: bool,
    },
    McpBridgeRequest(crate::mcp_bridge::McpBridgeRequest),
    PilotToolRequest(crate::browser::PilotToolDispatchRequest),
    WorkTabExtractTrigger {
        window_id: Option<WindowId>,
        tab_id: String,
        token: String,
    },
    WorkTabDomExtracted {
        tab_id: String,
        request_id: String,
        texts: Vec<String>,
        links: Vec<crate::webview2_hooks::WorkExtractedLink>,
    },
    WorkExpeditionFinished {
        window_id: Option<WindowId>,
        expedition_id: String,
        ok: bool,
        canvas: Option<aether_pilot::WorkCanvas>,
        summary: String,
        error: Option<String>,
    },
    PilotRejectRunCheckpoints {
        window_id: Option<WindowId>,
        run_id: Option<String>,
    },
    ExtensionToggleCommitted {
        source_window_id: Option<WindowId>,
        ipc_id: String,
        extension: aether_core::models::InstalledExtension,
        manifest: aether_core::models::ExtensionsManifest,
        enabled: bool,
    },
    ExtensionRemoveCommitted {
        source_window_id: Option<WindowId>,
        ipc_id: String,
        extension: aether_core::models::InstalledExtension,
        manifest: aether_core::models::ExtensionsManifest,
    },
    QuitApp,
}
