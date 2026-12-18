import type {
  AetherModManifest,
  AiChatMessage,
  AiChatResponse,
  AiModelsResponse,
  AiPosture,
  AiStreamChunkPayload,
  AiStreamDonePayload,
  AiStreamStartResponse,
  AppInstallStatus,
  AppUpdateState,
  Bookmark,
  BrowserSettings,
  BrowserSnapshot,
  BrowserProfile,
  ByocProvider,
  CheckpointChallenge,
  ChromeLayoutInsets,
  ClosedTabEntry,
  DetectedBrowser,
  DownloadItem,
  EcoMode,
  EcoPolicy,
  ExtensionInstallResult,
  ExtensionsManifest,
  FilterListInfo,
  FilterListsStatus,
  FindInPageResult,
  GlanceState,
  HistoryEntry,
  ImportOptions,
  ImportResult,
  MediaSessionInfo,
  MemoryFact,
  OmniboxSuggestion,
  OverlayCutoutRect,
  PilotBoostResult,
  PilotStatus,
  PilotTidyResult,
  ProfileSwitchResult,
  ProfilesManifest,
  PwaManifestSummary,
  ReaderModeContent,
  ReadingListItem,
  ResourceLimiterConfig,
  ScreenshotClip,
  ScreenshotMode,
  ScreenshotResult,
  SessionSnapshot,
  SidebarAppState,
  SiteBoostConfig,
  SpaceRouteEventPayload,
  SpaceRouteTestResult,
  SpaceRoutingRule,
  SplitLayoutPreset,
  SplitPaneSlot,
  SplitViewState,
  SyncPairingResult,
  SyncTier,
  SystemMetrics,
  Tab,
  TabFolder,
  TabGroup,
  TabGroupColor,
  TabMetricsDeltaMap,
  TabPinTier,
  ThemeMode,
  TranslateStatePayload,
  VaultPasskeySummary,
  VaultSshKeySummary,
  WindowState,
  Workspace,
  WorkspaceUpdate,
} from './types';
import type {
  BlockedRequestEvent,
  ClearBrowsingDataOptions,
  FolderPickResult,
  ForgetfulDomainToggleResult,
  InlineAutofillKind,
  InlineAutofillRequest,
  InlineAutofillResult,
  PasswordGenOptions,
  PermissionDecision,
  PermissionPromptPayload,
  PermissionPromptResponsePayload,
  PermissionType,
  SecurityAuditSummary,
  ShieldConfig,
  ShieldStats,
  SitePermissionRecord,
  SiteSecurityInfo,
  SiteShieldOverride,
  TotpCode,
  TunnelConfig,
  TunnelMode,
  TunnelStatus,
  TunnelTestResult,
  VaultAddress,
  VaultAddressInput,
  VaultAutofillStatePayload,
  VaultBreachReport,
  VaultCard,
  VaultCardInput,
  VaultCardSummary,
  VaultCommitPromptResult,
  VaultEntry,
  VaultEntrySummary,
  VaultHealthReport,
  VaultHelloStatus,
  VaultPasswordPromptPayload,
  VaultStatus,
  SyncConfigPatch,
  SyncOperationResult,
  SyncSetupResult,
  SyncStatus,
} from './security-types';

/**
 * Canonical IPC channel names for Aether Browser v2 (React Renderer <-> Native Rust WebView2).
 * Renderer invokes Rust via `IPC_INVOKE.*`, and Rust pushes state updates via `IPC_EVENTS.*`.
 */
export const IPC_INVOKE = {
  // Bootstrap & Window
  APP_GET_SNAPSHOT: 'app:get-snapshot',
  CHROME_READY: 'chrome:ready',
  WINDOW_NEW: 'window:new',
  WINDOW_START_DRAG: 'window:start-drag',
  WINDOW_MINIMIZE: 'window:minimize',
  WINDOW_MAXIMIZE_TOGGLE: 'window:maximize-toggle',
  WINDOW_CLOSE: 'window:close',
  WINDOW_FULLSCREEN_TOGGLE: 'window:fullscreen-toggle',
  WINDOW_SET_INSETS: 'window:set-insets',
  WINDOW_SET_OVERLAY_VISIBLE: 'window:set-overlay-visible',
  WINDOW_SET_OVERLAY_CUTOUTS: 'window:set-overlay-cutouts',

  // Tabs
  TAB_CREATE: 'tab:create',
  TAB_CLOSE: 'tab:close',
  TABS_CLOSE_TO_RIGHT: 'tabs:close-to-right',
  TABS_CLOSE_MANY: 'tabs:close-many',
  TAB_ACTIVATE: 'tab:activate',
  TAB_REOPEN_CLOSED: 'tab:reopen-closed',
  TABS_GET_CLOSED: 'tabs:get-closed',
  TAB_DUPLICATE: 'tab:duplicate',
  TAB_PIN_TOGGLE: 'tab:pin-toggle',
  TAB_SET_PIN_TIER: 'tab:set-pin-tier',
  TAB_SET_FOLDER: 'tab:set-folder',
  TAB_MUTE_TOGGLE: 'tab:mute-toggle',
  TAB_REORDER: 'tab:reorder',
  TAB_DETACH_TO_WINDOW: 'tab:detach-to-window',
  TAB_DRAG_HOVER: 'tab:drag-hover',
  TAB_NAVIGATE: 'tab:navigate',
  TAB_GO_BACK: 'tab:go-back',
  TAB_GO_FORWARD: 'tab:go-forward',
  TAB_GET_NAV_HISTORY: 'tab:get-nav-history',
  TAB_RELOAD: 'tab:reload',
  TAB_STOP: 'tab:stop',
  TAB_SET_ZOOM: 'tab:set-zoom',
  ZOOM_SET: 'zoom:set',
  ZOOM_GET: 'zoom:get',
  TAB_SET_SCROLL_Y: 'tabs:set-scroll-y',
  TAB_HIBERNATE: 'tab:hibernate',
  TAB_WAKE: 'tab:wake',
  TAB_HIBERNATE_INACTIVE: 'tab:hibernate-inactive',
  TAB_FIND_IN_PAGE: 'tab:find-in-page',
  TAB_STOP_FIND: 'tab:stop-find',
  TAB_TOGGLE_DEVTOOLS: 'tab:toggle-devtools',
  TAB_CAPTURE_SCREENSHOT: 'tab:capture-screenshot',
  SCREENSHOT_CAPTURE: 'screenshot:capture',
  TAB_PRINT: 'tab:print',
  TAB_SAVE_PDF: 'tab:save-pdf',
  TAB_GET_READER_CONTENT: 'tab:get-reader-content',
  TAB_SET_GROUP: 'tab:set-group',
  TAB_MOVE_TO_WORKSPACE: 'tab:move-to-workspace',
  TAB_PIP: 'tab:pip',
  TAB_TRANSLATE: 'tab:translate',
  TAB_TRANSLATE_IN_PLACE: 'tab:translate-in-place',
  TAB_TRANSLATE_RESTORE: 'tab:translate-restore',
  TRANSLATE_TEXT: 'translate:text',
  TAB_CONTEXT_ACTION: 'tab:context-action',
  TAB_APPLY_BOOST: 'tab:apply-boost',
  TAB_COPY_CLEAN_URL: 'tab:copy-clean-url',
  TAB_VIEW_SOURCE: 'tab:view-source',
  TABS_ARCHIVE_TODAY: 'tabs:archive-today',

  // Tab Groups & Folders
  GROUP_CREATE: 'group:create',
  GROUP_UPDATE: 'group:update',
  GROUP_DELETE: 'group:delete',
  FOLDERS_UPSERT: 'folders:upsert',
  FOLDERS_DELETE: 'folders:delete',

  // Workspaces / Multi-Account Containers
  WORKSPACE_CREATE: 'workspace:create',
  WORKSPACE_SWITCH: 'workspace:switch',
  WORKSPACE_UPDATE: 'workspace:update',
  WORKSPACE_DELETE: 'workspace:delete',
  WORKSPACE_SET_ROUTING_RULES: 'workspace:set-routing-rules',
  WORKSPACE_TEST_ROUTE: 'workspace:test-route',
  WORKSPACE_LOCK: 'workspace:lock',
  WORKSPACE_UNLOCK: 'workspace:unlock',

  // Split View
  SPLIT_ENABLE: 'split:enable',
  SPLIT_DISABLE: 'split:disable',
  SPLIT_SET_RATIO: 'split:set-ratio',
  SPLIT_SWAP: 'split:swap',
  SPLIT_SET_ACTIVE_PANE: 'split:set-active-pane',
  SPLIT_SET_LAYOUT: 'split:set-layout',
  SPLIT_SET_PANES: 'split:set-panes',
  SPLIT_SET_RATIOS: 'split:set-ratios',

  // Glance / Peek
  GLANCE_OPEN: 'glance:open',
  GLANCE_CLOSE: 'glance:close',
  GLANCE_PROMOTE_TO_TAB: 'glance:promote-to-tab',
  GLANCE_PROMOTE_TO_SPLIT: 'glance:promote-to-split',

  // Omnibox
  OMNIBOX_SUGGEST: 'omnibox:suggest',

  // Bookmarks
  BOOKMARKS_LIST: 'bookmarks:list',
  BOOKMARKS_ADD: 'bookmarks:add',
  BOOKMARKS_REMOVE: 'bookmarks:remove',
  BOOKMARKS_UPDATE: 'bookmarks:update',
  BOOKMARKS_REORDER: 'bookmarks:reorder',
  BOOKMARKS_RENAME_FOLDER: 'bookmarks:rename-folder',
  BOOKMARKS_DELETE_FOLDER: 'bookmarks:delete-folder',
  BOOKMARKS_IS_BOOKMARKED: 'bookmarks:is-bookmarked',
  BOOKMARKS_EXPORT_HTML: 'bookmarks:export-html',
  BOOKMARKS_IMPORT_HTML: 'bookmarks:import-html',

  // History
  HISTORY_QUERY: 'history:query',
  HISTORY_DELETE: 'history:delete',
  HISTORY_DELETE_DOMAIN: 'history:delete-domain',
  HISTORY_DELETE_BATCH: 'history:delete-batch',
  HISTORY_CLEAR: 'history:clear',

  // Downloads & Dialogs
  DOWNLOADS_LIST: 'downloads:list',
  DOWNLOADS_PAUSE: 'downloads:pause',
  DOWNLOADS_RESUME: 'downloads:resume',
  DOWNLOADS_CANCEL: 'downloads:cancel',
  DOWNLOADS_DELETE: 'downloads:delete',
  DOWNLOADS_OPEN: 'downloads:open',
  DOWNLOADS_SHOW_IN_FOLDER: 'downloads:show-in-folder',
  SHELL_SHOW_FILE_IN_FOLDER: 'shell:show-file-in-folder',
  DOWNLOADS_CLEAR_COMPLETED: 'downloads:clear-completed',
  DIALOG_PICK_FOLDER: 'dialog:pick-folder',

  // Settings, Performance, Eco & Resource Limiter
  SETTINGS_GET: 'settings:get',
  SETTINGS_UPDATE: 'settings:update',
  PERF_GET_METRICS: 'perf:get-metrics',
  PERF_SET_ECO_MODE: 'perf:set-eco-mode',
  PERF_UPDATE_ECO_POLICY: 'perf:update-eco-policy',
  PERF_UPDATE_LIMITER: 'perf:update-limiter',
  PERF_TRIM_MEMORY: 'perf:trim-memory',
  PERF_KILL_TAB: 'perf:kill-tab',
  PERF_SET_TELEMETRY_ACTIVE: 'perf:set-telemetry-active',

  // Security, Shield, Filter Lists & Permissions
  SECURITY_GET_SHIELD_CONFIG: 'security:get-shield-config',
  SECURITY_UPDATE_SHIELD_CONFIG: 'security:update-shield-config',
  SECURITY_SET_SITE_OVERRIDE: 'security:set-site-override',
  SECURITY_TOGGLE_WHITELIST: 'security:toggle-whitelist',
  SECURITY_TOGGLE_FORGETFUL_DOMAIN: 'security:toggle-forgetful-domain',
  SECURITY_GET_SHIELD_STATS: 'security:get-shield-stats',
  SECURITY_RESET_SHIELD_STATS: 'security:reset-shield-stats',
  SECURITY_GET_SITE_INFO: 'security:get-site-info',
  SECURITY_GET_PERMISSIONS: 'security:get-permissions',
  SECURITY_SET_PERMISSION: 'security:set-permission',
  SECURITY_RESPOND_PERMISSION_PROMPT: 'security:respond-permission-prompt',
  SECURITY_CLEAR_PERMISSIONS: 'security:clear-permissions',
  SECURITY_ALLOW_CERT_BYPASS: 'security:allow-cert-bypass',
  SECURITY_CLEAR_SITE_DATA: 'security:clear-site-data',
  PRIVACY_CLEAR_BROWSING_DATA: 'privacy:clear-browsing-data',
  SECURITY_PANIC_BURN: 'security:panic-burn',
  SECURITY_GET_AUDIT: 'security:get-audit',
  SHIELD_GET_FILTER_LISTS: 'shield:get-filter-lists',
  SHIELD_UPDATE_FILTER_LISTS: 'shield:update-filter-lists',
  SHIELD_SET_FILTER_LIST_ENABLED: 'shield:set-filter-list-enabled',
  SHIELD_ADD_CUSTOM_FILTER_URL: 'shield:add-custom-filter-url',
  SHIELD_REMOVE_CUSTOM_FILTER_URL: 'shield:remove-custom-filter-url',
  SHORTCUTS_SET_RECORDING: 'shortcuts:set-recording',

  // Password Vault Pro
  VAULT_GET_STATUS: 'vault:get-status',
  VAULT_SETUP: 'vault:setup',
  VAULT_UNLOCK: 'vault:unlock',
  VAULT_LOCK: 'vault:lock',
  VAULT_SET_AUTO_LOCK: 'vault:set-auto-lock',
  VAULT_CHANGE_MASTER_PASSWORD: 'vault:change-master-password',
  VAULT_LIST: 'vault:list',
  VAULT_GET: 'vault:get',
  VAULT_SAVE: 'vault:save',
  VAULT_DELETE: 'vault:delete',
  VAULT_GENERATE_PASSWORD: 'vault:generate-password',
  VAULT_TOTP: 'vault:totp',
  VAULT_HEALTH: 'vault:health',
  VAULT_CHECK_BREACHES: 'vault:check-breaches',
  VAULT_COMMIT_PROMPT: 'vault:commit-prompt',
  VAULT_DISMISS_PROMPT: 'vault:dismiss-prompt',
  VAULT_FILL_TAB: 'vault:fill-tab',
  VAULT_AUTOFILL_STATE: 'vault:autofill-state',
  VAULT_HELLO_STATUS: 'vault:hello-status',
  VAULT_HELLO_ENABLE: 'vault:hello-enable',
  VAULT_HELLO_DISABLE: 'vault:hello-disable',
  VAULT_UNLOCK_HELLO: 'vault:unlock-hello',
  VAULT_GET_CARDS: 'vault:get-cards',
  VAULT_GET_CARD: 'vault:get-card',
  VAULT_SAVE_CARD: 'vault:save-card',
  VAULT_DELETE_CARD: 'vault:delete-card',
  VAULT_GET_ADDRESSES: 'vault:get-addresses',
  VAULT_SAVE_ADDRESS: 'vault:save-address',
  VAULT_DELETE_ADDRESS: 'vault:delete-address',
  VAULT_AUTOFILL_INLINE: 'vault:autofill-inline',
  VAULT_PASSKEYS_LIST: 'vault:passkeys-list',
  VAULT_SSH_LIST: 'vault:ssh-list',

  // Extensions (MV3)
  EXTENSIONS_LIST: 'extensions:list',
  EXTENSIONS_INSTALL_UNPACKED: 'extensions:install-unpacked',
  EXTENSIONS_INSTALL_ARCHIVE: 'extensions:install-archive',
  EXTENSIONS_TOGGLE: 'extensions:toggle',
  EXTENSIONS_REMOVE: 'extensions:remove',
  EXTENSIONS_PIN: 'extensions:pin',

  // Profiles
  PROFILES_LIST: 'profiles:list',
  PROFILES_CREATE: 'profiles:create',
  PROFILES_UPDATE: 'profiles:update',
  PROFILES_DELETE: 'profiles:delete',
  PROFILES_SWITCH: 'profiles:switch',

  // Docked Sidebar App WebView
  SIDEBAR_GET_STATE: 'sidebar:get-state',
  SIDEBAR_OPEN_APP: 'sidebar:open-app',
  SIDEBAR_CLOSE_APP: 'sidebar:close-app',
  SIDEBAR_RESIZE: 'sidebar:resize',
  SIDEBAR_NAVIGATE: 'sidebar:navigate',

  // Boosts, Reading List, Notes & Sessions
  BOOSTS_LIST: 'boosts:list',
  BOOSTS_SAVE: 'boosts:save',
  BOOSTS_DELETE: 'boosts:delete',
  BOOST_START_ZAPPER: 'boost:start-zapper',
  BOOST_STOP_ZAPPER: 'boost:stop-zapper',
  READING_LIST_LIST: 'reading-list:list',
  READING_LIST_ADD: 'reading-list:add',
  READING_LIST_TOGGLE_READ: 'reading-list:toggle-read',
  READING_LIST_DELETE: 'reading-list:delete',
  NOTES_GET: 'notes:get',
  NOTES_SAVE: 'notes:save',
  SESSIONS_LIST: 'sessions:list',
  SESSIONS_SAVE: 'sessions:save',
  SESSIONS_RESTORE: 'sessions:restore',
  SESSIONS_DELETE: 'sessions:delete',
  SESSION_RESTORE_CRASH: 'session:restore-crash',

  // Browser Data Importer
  IMPORTER_DETECT: 'importer:detect',
  IMPORTER_RUN: 'importer:run',

  // Media Hub
  MEDIA_LIST: 'media:list',
  MEDIA_CONTROL: 'media:control',
  MEDIA_REDOCK_PIP: 'media:redock-pip',

  // Privacy-First AI Assistant
  AI_CHAT: 'ai:chat',
  AI_CHAT_STREAM: 'ai:chat-stream',
  AI_SUMMARIZE_TAB: 'ai:summarize-tab',
  AI_LIST_MODELS: 'ai:list-models',
  AI_CANCEL: 'ai:cancel',

  // Auto-Updater (GitHub Releases)
  UPDATER_GET_STATE: 'updater:get-state',
  UPDATER_CHECK: 'updater:check',
  UPDATER_DOWNLOAD: 'updater:download',
  UPDATER_INSTALL_AND_RESTART: 'updater:install-and-restart',

  // Windows Installation & Default Browser Integration
  APP_INSTALL_STATUS: 'app:install-status',
  APP_INSTALL_WINDOWS: 'app:install-windows',
  APP_OPEN_DEFAULT_APPS: 'app:open-default-apps',

  // Aether Tunnel (DPI Bypass & Embedded Tor)
  TUNNEL_GET_STATUS: 'tunnel:get-status',
  TUNNEL_GET_CONFIG: 'tunnel:get-config',
  TUNNEL_SET_MODE: 'tunnel:set-mode',
  TUNNEL_UPDATE_CONFIG: 'tunnel:update-config',
  TUNNEL_NEW_TOR_CIRCUIT: 'tunnel:new-tor-circuit',
  TUNNEL_TEST_CONNECTION: 'tunnel:test-connection',

  // Sensitive Clipboard
  CLIPBOARD_WRITE_SENSITIVE: 'clipboard:write-sensitive',
  CLIPBOARD_CLEAR_IF_MATCHES: 'clipboard:clear-if-matches',

  // Zero-Knowledge E2EE Sync
  SYNC_GET_STATUS: 'sync:get-status',
  SYNC_SETUP_KEY: 'sync:setup-key',
  SYNC_CONFIGURE: 'sync:configure',
  SYNC_EXPORT_BUNDLE: 'sync:export-bundle',
  SYNC_IMPORT_BUNDLE: 'sync:import-bundle',
  SYNC_RUN_NOW: 'sync:run-now',
  SYNC_DISCONNECT: 'sync:disconnect',
  SYNC_CREATE_PAIRING: 'sync:create-pairing',
  SYNC_JOIN_PAIRING: 'sync:join-pairing',
  SYNC_SET_TIER: 'sync:set-tier',
  SYNC_BYOC_PICK_FOLDER: 'sync:byoc-pick-folder',
  SYNC_BYOC_SYNC_NOW: 'sync:byoc-sync-now',

  // Aether Pilot (Agentic AI & Checkpoints)
  PILOT_SET_POSTURE: 'pilot:set-posture',
  PILOT_GET_STATUS: 'pilot:get-status',
  PILOT_CHECKPOINT_APPROVE: 'pilot:checkpoint-approve',
  PILOT_CHECKPOINT_REJECT: 'pilot:checkpoint-reject',
  PILOT_TIDY_TABS: 'pilot:tidy-tabs',
  PILOT_GENERATE_BOOST: 'pilot:generate-boost',
  PILOT_MEMORY_LIST: 'pilot:memory-list',
  PILOT_MEMORY_UPSERT: 'pilot:memory-upsert',
  PILOT_MEMORY_DELETE: 'pilot:memory-delete',

  // PWA Installer & Declarative Aether Mods
  PWA_INSPECT_MANIFEST: 'pwa:inspect-manifest',
  PWA_INSTALL_APP: 'pwa:install-app',
  MODS_LIST: 'mods:list',
  MODS_SAVE: 'mods:save',
  MODS_TOGGLE: 'mods:toggle',
  MODS_REMOVE: 'mods:remove',
} as const;

export const IPC_EVENTS = {
  TABS_UPDATED: 'event:tabs-updated',
  GROUPS_UPDATED: 'event:groups-updated',
  WORKSPACES_UPDATED: 'event:workspaces-updated',
  SPLIT_VIEW_UPDATED: 'event:split-view-updated',
  WINDOW_STATE_UPDATED: 'event:window-state-updated',
  SETTINGS_UPDATED: 'event:settings-updated',
  METRICS_UPDATED: 'event:metrics-updated',
  TAB_METRICS_UPDATED: 'event:tab-metrics-updated',
  DOWNLOADS_UPDATED: 'event:downloads-updated',
  SHIELD_STATS_UPDATED: 'event:shield-stats-updated',
  SHIELD_BLOCKED_REQUEST: 'event:shield-blocked-request',
  FIND_IN_PAGE_RESULT: 'event:find-in-page-result',
  SHORTCUT_TRIGGERED: 'event:shortcut-triggered',
  OPEN_COMMAND_PALETTE: 'event:open-command-palette',
  ZAPPER_SELECTED: 'event:zapper-selected',
  STATUS_BAR_TEXT: 'event:status-bar-text',
  DISMISS_OVERLAYS: 'event:dismiss-overlays',
  TRANSLATE_STATE: 'event:translate-state',
  VAULT_STATUS: 'event:vault-status',
  VAULT_PASSWORD_PROMPT: 'event:vault-password-prompt',
  VAULT_AUTOFILL_STATE: 'event:vault-autofill-state',
  VAULT_CARDS_UPDATED: 'event:vault-cards-updated',
  VAULT_ADDRESSES_UPDATED: 'event:vault-addresses-updated',
  INLINE_AUTOFILL_REQUESTED: 'event:inline-autofill-requested',
  EXTENSIONS_UPDATED: 'event:extensions-updated',
  PROFILES_UPDATED: 'event:profiles-updated',
  SIDEBAR_UPDATED: 'event:sidebar-updated',
  PERMISSION_PROMPT: 'event:permission-prompt',
  APP_UPDATE_STATE: 'event:app-update-state',
  TUNNEL_STATUS_CHANGED: 'event:tunnel-status-changed',
  TAB_DROP_PREVIEW: 'event:tab-drop-preview',
  TAB_UNRESPONSIVE: 'event:tab-unresponsive',
  AI_STREAM_CHUNK: 'event:ai-stream-chunk',
  AI_STREAM_DONE: 'event:ai-stream-done',
  SYNC_STATUS_UPDATED: 'event:sync-status-updated',
  GLANCE_UPDATED: 'event:glance-updated',
  PILOT_STATUS_UPDATED: 'event:pilot-status-updated',
  PWA_APPS_UPDATED: 'event:pwa-apps-updated',
  MODS_UPDATED: 'event:mods-updated',
  FOLDERS_UPDATED: 'event:folders-updated',
  SPACE_ROUTED: 'event:space-routed',
  SPACE_ROUTE_PROMPT: 'event:space-route-prompt',
} as const;

export type IpcInvokeChannel = (typeof IPC_INVOKE)[keyof typeof IPC_INVOKE];
export type IpcEventChannel = (typeof IPC_EVENTS)[keyof typeof IPC_EVENTS];

export interface CreateTabOptions {
  url?: string;
  workspaceId?: string;
  groupId?: string | null;
  activate?: boolean;
  isPinned?: boolean;
  isPrivate?: boolean;
  parentTabId?: string | null;
}

export interface AiDraftConfig {
  provider?: string;
  endpoint?: string;
  model?: string;
  apiKey?: string;
}

export interface AetherAPI {
  app: {
    getSnapshot(): Promise<BrowserSnapshot>;
    getInstallStatus(): Promise<AppInstallStatus>;
    installToWindows(desktopShortcut?: boolean): Promise<AppInstallStatus>;
    openDefaultApps(): Promise<boolean>;
  };
  window: {
    chromeReady(): Promise<boolean>;
    newWindow(options?: { url?: string; isPrivate?: boolean; workspaceId?: string }): Promise<{ ok: boolean }>;
    startDrag(tabId?: string): void;
    minimize(): Promise<void>;
    toggleMaximize(): Promise<WindowState>;
    close(): Promise<void>;
    toggleFullScreen(): Promise<WindowState>;
    setInsets(insets: ChromeLayoutInsets): Promise<void>;
    setOverlayVisible(visible: boolean): Promise<void>;
    setOverlayCutouts(
      rects: OverlayCutoutRect[],
      interactive: boolean,
      preserveChromeFocus?: boolean
    ): Promise<void>;
  };
  tabs: {
    create(options?: CreateTabOptions): Promise<Tab>;
    close(tabId: string): Promise<void>;
    closeToRight(tabId: string): Promise<number>;
    closeMany(tabIds: string[]): Promise<number>;
    activate(tabId: string): Promise<void>;
    reopenClosed(): Promise<Tab | null>;
    getClosed(): Promise<ClosedTabEntry[]>;
    duplicate(tabId: string): Promise<Tab | null>;
    togglePin(tabId: string): Promise<Tab | null>;
    toggleMute(tabId: string): Promise<Tab | null>;
    reorder(tabId: string, toIndexOrId: number | string, placeAfter?: boolean): Promise<void>;
    detachToWindow(
      tabId: string,
      position?: { screenX?: number; screenY?: number }
    ): Promise<{ ok: boolean }>;
    dragHover(active: boolean): Promise<void>;
    navigate(tabId: string, input: string): Promise<void>;
    goBack(tabId: string): Promise<void>;
    goForward(tabId: string): Promise<void>;
    getNavHistory?(tabId: string, dir: 'back' | 'forward'): Promise<HistoryEntry[]>;
    reload(tabId: string, ignoreCache?: boolean): Promise<void>;
    stop(tabId: string): Promise<void>;
    setZoom(tabId: string, factor: number): Promise<number>;
    setScrollY(tabId: string, scrollY: number): Promise<boolean>;
    hibernate(tabId: string): Promise<boolean>;
    wake(tabId: string): Promise<boolean>;
    hibernateInactive(): Promise<number>;
    findInPage(
      tabId: string,
      text: string,
      options?: { forward?: boolean; matchCase?: boolean; findNext?: boolean }
    ): Promise<void>;
    stopFind(tabId: string): Promise<void>;
    toggleDevTools(tabId: string): Promise<void>;
    captureScreenshot(
      tabId: string,
      mode?: ScreenshotMode,
      clip?: ScreenshotClip
    ): Promise<ScreenshotResult | null>;
    print(tabId: string): Promise<void>;
    printToPdf(tabId: string): Promise<{ ok: boolean; path: string | null }>;
    getReaderContent(tabId: string): Promise<ReaderModeContent | null>;
    setGroup(tabId: string, groupId: string | null): Promise<void>;
    moveToWorkspace(tabId: string, workspaceId: string): Promise<void>;
    togglePip(tabId: string): Promise<{ ok: boolean; error?: string }>;
    translate(tabId: string, targetLang: string): Promise<void>;
    translateInPlace(tabId: string, targetLang: string): Promise<{ ok: boolean; count?: number }>;
    translateRestore(tabId: string): Promise<{ ok: boolean }>;
    translateText(
      text: string,
      targetLang: string
    ): Promise<{ ok?: boolean; translatedText?: string }>;
    contextAction(
      tabId: string,
      action: string,
      payload?: string
    ): Promise<{ ok: boolean; path?: string }>;
    copyCleanUrl(tabId: string, fallbackUrl?: string): Promise<string>;
    viewSource(tabId: string): Promise<void>;
    archiveToday?(olderThanHours?: number): Promise<number>;
    setPinTier?(
      tabId: string,
      pinTier: TabPinTier,
      essentialContainerId?: string
    ): Promise<Tab | null>;
    setFolder?(tabId: string, folderId: string | null): Promise<Tab | null>;
  };
  folders?: {
    upsert(folder: TabFolder): Promise<TabFolder[]>;
    delete(folderId: string): Promise<TabFolder[]>;
  };
  zoom: {
    get(origin: string): Promise<number>;
    set(origin: string, factor: number): Promise<number>;
  };
  screenshot: {
    capture(mode: ScreenshotMode, clip?: ScreenshotClip): Promise<ScreenshotResult | null>;
  };
  groups: {
    create(name: string, color: TabGroupColor, workspaceId?: string): Promise<TabGroup>;
    update(
      groupId: string,
      patch: Partial<Pick<TabGroup, 'name' | 'color' | 'collapsed'>>
    ): Promise<TabGroup | null>;
    delete(groupId: string): Promise<void>;
  };
  workspaces: {
    create(
      name: string,
      icon: string,
      color: TabGroupColor,
      isPrivate?: boolean,
      strictIsolation?: boolean,
      themeOverride?: ThemeMode | '',
      accentOverride?: string
    ): Promise<Workspace>;
    switch(workspaceId: string, targetTabId?: string): Promise<void>;
    update(
      workspaceId: string,
      patch: Partial<
        Omit<WorkspaceUpdate, 'id'> &
          Pick<
            Workspace,
            'name' | 'icon' | 'color' | 'strictIsolation' | 'themeOverride' | 'accentOverride'
          >
      >
    ): Promise<Workspace | null>;
    delete(workspaceId: string): Promise<void>;
    setRoutingRules?(workspaceId: string, rules: SpaceRoutingRule[]): Promise<Workspace | null>;
    testRoute?(
      url: string,
      currentWorkspaceId?: string,
      openerTabId?: string | null
    ): Promise<SpaceRouteTestResult>;
    lock?(workspaceId: string): Promise<{ ok: boolean; locked: boolean }>;
    unlock?(workspaceId: string): Promise<{ ok: boolean; locked: boolean }>;
  };
  splitView: {
    enable(leftTabId?: string, rightTabId?: string): Promise<SplitViewState>;
    disable(): Promise<SplitViewState>;
    setRatio(ratio: number): Promise<SplitViewState>;
    swap(): Promise<SplitViewState>;
    setActivePane(pane: 'left' | 'right'): Promise<SplitViewState>;
    setLayout?(layout: SplitLayoutPreset): Promise<SplitViewState>;
    setPanes?(panes: SplitPaneSlot[]): Promise<SplitViewState>;
    setRatios?(ratios: {
      ratio?: number;
      secondaryRatio?: number;
      crossRatio?: number;
    }): Promise<SplitViewState>;
  };
  glance?: {
    open(url: string, sourceTabId?: string | null): Promise<GlanceState>;
    close(): Promise<GlanceState>;
    promoteToTab(): Promise<Tab | null>;
    promoteToSplit(): Promise<SplitViewState>;
  };
  omnibox: {
    suggest(query: string): Promise<OmniboxSuggestion[]>;
  };
  bookmarks: {
    list(): Promise<Bookmark[]>;
    add(bookmark: Omit<Bookmark, 'id' | 'createdAt'>): Promise<Bookmark>;
    remove(id: string): Promise<boolean>;
    update(
      id: string,
      patch: Partial<Pick<Bookmark, 'title' | 'url' | 'folder'>>
    ): Promise<Bookmark | null>;
    reorder(orderedIds: string[]): Promise<Bookmark[]>;
    renameFolder(oldName: string, newName: string): Promise<Bookmark[]>;
    deleteFolder(name: string): Promise<Bookmark[]>;
    isBookmarked(url: string): Promise<boolean>;
    exportHtml(): Promise<string>;
    importHtml(html: string): Promise<number>;
  };
  history: {
    query(search?: string, limit?: number, workspaceId?: string | null): Promise<HistoryEntry[]>;
    delete(id: string): Promise<boolean>;
    deleteDomain(domain: string, workspaceId?: string | null): Promise<number>;
    deleteBatch(ids: string[]): Promise<number>;
    clear(range?: 'hour' | 'day' | 'week' | 'all', workspaceId?: string | null): Promise<void>;
  };
  downloads: {
    list(): Promise<DownloadItem[]>;
    pause(id: string): Promise<boolean>;
    resume(id: string): Promise<boolean>;
    cancel(id: string): Promise<boolean>;
    delete(id: string): Promise<boolean>;
    open(id: string, confirmDangerous?: boolean): Promise<boolean>;
    showInFolder(id: string): Promise<boolean>;
    clearCompleted(): Promise<void>;
  };
  shell?: {
    showFileInFolder(filePath: string): Promise<boolean>;
  };
  dialog: {
    pickFolder(initialDir?: string): Promise<FolderPickResult>;
  };
  settings: {
    get(): Promise<BrowserSettings>;
    update(patch: Partial<BrowserSettings>): Promise<BrowserSettings>;
  };
  performance: {
    getMetrics(): Promise<SystemMetrics>;
    setEcoMode(mode: EcoMode): Promise<EcoPolicy>;
    updateEcoPolicy(patch: Partial<EcoPolicy>): Promise<EcoPolicy>;
    updateLimiter(patch: Partial<ResourceLimiterConfig>): Promise<ResourceLimiterConfig>;
    trimMemory(): Promise<{ ok: boolean; freedMB?: number }>;
    killTab(tabId: string): Promise<boolean>;
    setTelemetryActive(active: boolean): Promise<boolean>;
  };
  security: {
    getShieldConfig(): Promise<ShieldConfig>;
    updateShieldConfig(patch: Partial<ShieldConfig>): Promise<ShieldConfig>;
    setSiteOverride(host: string, override: Partial<SiteShieldOverride> | null): Promise<ShieldConfig>;
    toggleWhitelist(origin: string): Promise<boolean>;
    toggleForgetfulDomain(domain: string): Promise<ForgetfulDomainToggleResult>;
    getShieldStats(): Promise<ShieldStats>;
    resetShieldStats(): Promise<void>;
    getSiteInfo(url: string, tabId?: string): Promise<SiteSecurityInfo>;
    getPermissions(origin?: string): Promise<SitePermissionRecord[]>;
    setPermission(
      origin: string,
      permission: PermissionType,
      decision: PermissionDecision
    ): Promise<void>;
    respondPermissionPrompt(payload: PermissionPromptResponsePayload): Promise<{ ok: boolean }>;
    clearPermissions(origin?: string): Promise<void>;
    allowCertBypass?(originUrl: string): Promise<{ ok: boolean }>;
    clearBrowsingData(options: ClearBrowsingDataOptions): Promise<void>;
    clearSiteData?(origin: string, partition?: string): Promise<void>;
    panicBurn(): Promise<{ ok: boolean }>;
    getAudit(): Promise<SecurityAuditSummary>;
    getFilterLists(): Promise<FilterListsStatus>;
    updateFilterLists(): Promise<{ ok?: boolean; totalRules?: number; lists?: FilterListInfo[] }>;
    setFilterListEnabled?(
      id: string,
      enabled: boolean
    ): Promise<{ ok?: boolean; totalRules?: number; lists?: FilterListInfo[] }>;
    addCustomFilterUrl?(
      url: string
    ): Promise<{ ok?: boolean; id?: string; totalRules?: number; lists?: FilterListInfo[] }>;
    removeCustomFilterUrl?(
      url: string
    ): Promise<{ ok?: boolean; totalRules?: number; lists?: FilterListInfo[] }>;
  };
  vault: {
    getStatus(): Promise<VaultStatus>;
    setup(masterPassword: string): Promise<boolean>;
    unlock(masterPassword: string): Promise<boolean>;
    lock(): Promise<void>;
    setAutoLock(minutes: number): Promise<VaultStatus>;
    changeMasterPassword(
      currentPassword: string,
      newPassword: string
    ): Promise<{ ok: boolean; error?: string }>;
    list(origin?: string): Promise<VaultEntrySummary[]>;
    get(id: string): Promise<VaultEntry | null>;
    save(
      entry: Omit<VaultEntry, 'id' | 'createdAt' | 'updatedAt'> & { id?: string }
    ): Promise<VaultEntrySummary>;
    delete(id: string): Promise<boolean>;
    generatePassword(length?: number, options?: PasswordGenOptions): Promise<string>;
    getTotp(id: string): Promise<TotpCode | null>;
    getHealth(): Promise<VaultHealthReport>;
    checkBreaches(): Promise<VaultBreachReport>;
    commitPrompt(
      promptId: string,
      username?: string,
      title?: string
    ): Promise<VaultCommitPromptResult>;
    dismissPrompt(): Promise<void>;
    fillTab(tabId: string, entryId: string): Promise<{ ok: boolean }>;
    getAutofillState(tabId?: string): Promise<VaultAutofillStatePayload>;
    helloStatus(): Promise<VaultHelloStatus>;
    helloEnable(masterPassword?: string, clearOnLock?: boolean): Promise<VaultHelloStatus>;
    helloDisable(): Promise<VaultHelloStatus>;
    unlockHello(): Promise<boolean>;
    getCards(): Promise<VaultCardSummary[]>;
    getCard(id: string): Promise<VaultCard | null>;
    saveCard(card: VaultCardInput): Promise<VaultCardSummary>;
    deleteCard(id: string): Promise<boolean>;
    getAddresses(): Promise<VaultAddress[]>;
    saveAddress(address: VaultAddressInput): Promise<VaultAddress>;
    deleteAddress(id: string): Promise<boolean>;
    autofillInline(payload: {
      tabId?: string;
      kind: InlineAutofillKind;
      itemId?: string;
    }): Promise<InlineAutofillResult>;
    passkeysList?(rpId?: string): Promise<VaultPasskeySummary[]>;
    sshList?(workspaceId?: string): Promise<VaultSshKeySummary[]>;
  };
  extensions: {
    list(): Promise<ExtensionsManifest>;
    installUnpacked(path?: string): Promise<ExtensionInstallResult>;
    installArchive(path?: string): Promise<ExtensionInstallResult>;
    toggle(id: string, enabled: boolean): Promise<ExtensionsManifest>;
    remove(id: string): Promise<ExtensionsManifest>;
    pin?(id: string, pinned: boolean): Promise<ExtensionsManifest>;
  };
  profiles: {
    list(): Promise<ProfilesManifest>;
    create(
      payload: string | { name: string; avatarColor?: string; avatarEmoji?: string }
    ): Promise<BrowserProfile>;
    update(patch: {
      id: string;
      name?: string;
      avatarColor?: string;
      avatarEmoji?: string;
    }): Promise<BrowserProfile>;
    delete(id: string): Promise<ProfilesManifest>;
    switch(id: string): Promise<ProfileSwitchResult>;
  };
  sidebar: {
    getState(): Promise<SidebarAppState>;
    openApp(payload: { appId: string; url: string; width?: number }): Promise<SidebarAppState>;
    closeApp(): Promise<SidebarAppState>;
    resize(width: number): Promise<SidebarAppState>;
    navigate(url: string): Promise<SidebarAppState>;
  };
  boosts: {
    list(): Promise<Record<string, SiteBoostConfig>>;
    save(origin: string, config: SiteBoostConfig): Promise<void>;
    delete(origin: string): Promise<void>;
    apply(tabId: string, css: string): Promise<void>;
    startZapper?(tabId?: string): Promise<{ ok: boolean; active?: boolean; error?: string }>;
    stopZapper?(tabId?: string): Promise<{ ok: boolean; active?: boolean }>;
  };
  readingList: {
    list(): Promise<ReadingListItem[]>;
    add(item: { url: string; title: string; favicon?: string }): Promise<ReadingListItem>;
    toggleRead(id: string): Promise<void>;
    delete(id: string): Promise<void>;
  };
  notes: {
    get(): Promise<string>;
    save(text: string): Promise<void>;
  };
  sessions: {
    list(): Promise<SessionSnapshot[]>;
    save(name: string, fallbackTabs?: Array<{ url: string; title: string }>): Promise<SessionSnapshot | null>;
    restore(id: string): Promise<void>;
    delete(id: string): Promise<void>;
    restoreCrash(): Promise<{ ok: boolean; restoredCount?: number }>;
  };
  importer: {
    detect(): Promise<DetectedBrowser[]>;
    run(browserId: string, options?: ImportOptions): Promise<ImportResult>;
    run(options: ImportOptions & { browserId: string }): Promise<ImportResult>;
  };
  media: {
    list(): Promise<MediaSessionInfo[]>;
    control(tabId: string, action: 'play' | 'pause' | 'toggle' | 'mute' | 'unmute' | 'pip'): Promise<{ ok: boolean }>;
    redockPip?(tabId: string): Promise<{ ok: boolean; tabId?: string; workspaceId?: string; error?: string }>;
  };
  ai: {
    chat(
      messages: AiChatMessage[],
      options?: {
        tabId?: string;
        includePageContext?: boolean;
        draftConfig?: AiDraftConfig;
        requestId?: string;
      },
      draftConfig?: AiDraftConfig
    ): Promise<AiChatResponse>;
    chatStream(
      messages: AiChatMessage[],
      options?: {
        tabId?: string;
        includePageContext?: boolean;
        summarizeLang?: string;
        draftConfig?: AiDraftConfig;
        requestId?: string;
      },
      draftConfig?: AiDraftConfig
    ): Promise<AiStreamStartResponse>;
    summarizeTab(tabId: string, language?: string): Promise<AiChatResponse>;
    listModels(endpoint?: string): Promise<AiModelsResponse>;
    cancel(requestId?: string): Promise<boolean>;
  };
  updater: {
    getState(): Promise<AppUpdateState>;
    check(): Promise<AppUpdateState>;
    download(): Promise<AppUpdateState>;
    installAndRestart(): Promise<{ ok: boolean }>;
  };
  tunnel: {
    getStatus(): Promise<TunnelStatus>;
    getConfig(): Promise<TunnelConfig>;
    setMode(mode: TunnelMode): Promise<TunnelStatus>;
    updateConfig(patch: Partial<TunnelConfig>): Promise<TunnelStatus>;
    newTorCircuit(): Promise<{ ok: boolean }>;
    testConnection(): Promise<TunnelTestResult>;
  };
  shortcuts?: {
    setRecording(recording: boolean): Promise<void>;
  };
  clipboard?: {
    writeSensitive(text: string): Promise<boolean>;
    clearIfMatches(expected: string): Promise<boolean>;
  };
  sync: {
    getStatus(): Promise<SyncStatus>;
    setupKey(passphraseOrSecret: string, isRecoverySecret?: boolean): Promise<SyncSetupResult>;
    configure(config: SyncConfigPatch): Promise<SyncStatus>;
    exportBundle(filePath: string, passphrase?: string): Promise<SyncOperationResult>;
    importBundle(filePath: string, passphrase?: string): Promise<SyncOperationResult>;
    runNow(): Promise<SyncOperationResult>;
    disconnect(wipeLocalState?: boolean): Promise<SyncStatus>;
    createPairing?(): Promise<SyncPairingResult>;
    joinPairing?(code: string): Promise<SyncOperationResult>;
    setTier?(
      tier: SyncTier,
      config?: { byocProvider?: ByocProvider; byocPath?: string; endpointUrl?: string }
    ): Promise<SyncStatus>;
    byocPickFolder?(initialDir?: string): Promise<FolderPickResult>;
    byocSyncNow?(
      folderPath?: string
    ): Promise<
      SyncOperationResult & {
        deltasPulled?: number;
        deltaPushed?: string | null;
        checkpointApplied?: string | null;
      }
    >;
  };
  pilot?: {
    setPosture(posture: AiPosture): Promise<PilotStatus>;
    getStatus(): Promise<PilotStatus>;
    checkpointApprove(challengeId: string): Promise<{ ok: boolean }>;
    checkpointReject(challengeId: string): Promise<{ ok: boolean }>;
    tidyTabs(workspaceId?: string): Promise<PilotTidyResult>;
    generateBoost(origin: string, prompt: string): Promise<PilotBoostResult>;
    memoryList(query?: string): Promise<MemoryFact[]>;
    memoryUpsert(
      fact: Partial<MemoryFact> & { key: string; value: string }
    ): Promise<MemoryFact>;
    memoryDelete(id: string): Promise<boolean>;
  };
  pwa?: {
    inspectManifest(url: string): Promise<PwaManifestSummary | null>;
    installApp(
      manifestUrlOrSummary: string | PwaManifestSummary,
      workspaceId?: string
    ): Promise<PwaManifestSummary>;
  };
  mods?: {
    list(): Promise<AetherModManifest[]>;
    save(mod: AetherModManifest): Promise<AetherModManifest[]>;
    toggle(id: string, enabled: boolean): Promise<AetherModManifest[]>;
    remove(id: string): Promise<AetherModManifest[]>;
  };
  on: {
    tabsUpdated(
      cb: (payload: { tabs: Tab[]; activeTabId: string | null; activeWorkspaceId?: string }) => void
    ): () => void;
    groupsUpdated(cb: (groups: TabGroup[]) => void): () => void;
    workspacesUpdated(
      cb: (payload: { workspaces: Workspace[]; activeWorkspaceId: string }) => void
    ): () => void;
    splitViewUpdated(cb: (state: SplitViewState) => void): () => void;
    windowStateUpdated(cb: (state: WindowState) => void): () => void;
    settingsUpdated(cb: (settings: BrowserSettings) => void): () => void;
    metricsUpdated(cb: (metrics: SystemMetrics) => void): () => void;
    tabMetricsUpdated(cb: (metrics: TabMetricsDeltaMap) => void): () => void;
    downloadsUpdated(cb: (downloads: DownloadItem[]) => void): () => void;
    shieldStatsUpdated(cb: (stats: ShieldStats) => void): () => void;
    shieldBlockedRequest(cb: (event: BlockedRequestEvent) => void): () => void;
    findInPageResult(cb: (result: FindInPageResult) => void): () => void;
    shortcutTriggered(cb: (shortcutId: string) => void): () => void;
    openCommandPalette?(cb: (payload?: { source?: string }) => void): () => void;
    zapperSelected?(
      cb: (payload: {
        tabId: string;
        origin: string;
        selector: string;
        stopped?: boolean;
        config?: SiteBoostConfig;
      }) => void
    ): () => void;
    statusBarText(cb: (payload: { text: string; tabId?: string }) => void): () => void;
    dismissOverlays(cb: (payload?: { keepPersistent?: boolean } | void) => void): () => void;
    translateState(cb: (payload: TranslateStatePayload) => void): () => void;
    vaultStatus(cb: (status: VaultStatus) => void): () => void;
    vaultPasswordPrompt(cb: (payload: VaultPasswordPromptPayload | null) => void): () => void;
    vaultAutofillState(cb: (payload: VaultAutofillStatePayload) => void): () => void;
    vaultCardsUpdated(cb: (cards: VaultCardSummary[]) => void): () => void;
    vaultAddressesUpdated(cb: (addresses: VaultAddress[]) => void): () => void;
    inlineAutofillRequested(cb: (payload: InlineAutofillRequest) => void): () => void;
    extensionsUpdated(cb: (manifest: ExtensionsManifest) => void): () => void;
    profilesUpdated(cb: (manifest: ProfilesManifest) => void): () => void;
    sidebarUpdated(cb: (state: SidebarAppState) => void): () => void;
    permissionPrompt(cb: (payload: PermissionPromptPayload) => void): () => void;
    appUpdateState(cb: (state: AppUpdateState) => void): () => void;
    tunnelStatusChanged(cb: (status: TunnelStatus) => void): () => void;
    tabDropPreview(cb: (payload: { active: boolean; ratio?: number }) => void): () => void;
    tabUnresponsive(cb: (payload: { tabId: string; unresponsive?: boolean }) => void): () => void;
    aiStreamChunk(cb: (payload: AiStreamChunkPayload) => void): () => void;
    aiStreamDone(cb: (payload: AiStreamDonePayload) => void): () => void;
    syncStatusUpdated(cb: (status: SyncStatus) => void): () => void;
    glanceUpdated?(cb: (state: GlanceState) => void): () => void;
    foldersUpdated?(cb: (folders: TabFolder[]) => void): () => void;
    modsUpdated?(cb: (mods: AetherModManifest[]) => void): () => void;
    pilotCheckpoint?(cb: (challenge: CheckpointChallenge | null) => void): () => void;
    pilotStatusUpdated?(cb: (status: PilotStatus) => void): () => void;
    pwaAppsUpdated?(cb: (apps: PwaManifestSummary[]) => void): () => void;
    spaceRouted?(cb: (payload: SpaceRouteEventPayload) => void): () => void;
    spaceRoutePrompt?(cb: (payload: SpaceRouteEventPayload) => void): () => void;
  };
}
