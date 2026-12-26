import type {
  AetherModManifest,
  AiInlineActionPayload,
  AiStreamChunkPayload,
  AiStreamDonePayload,
  AppUpdateState,
  BrowserSettings,
  CheckpointChallenge,
  DownloadItem,
  ExtensionsManifest,
  FindInPageResult,
  GlanceState,
  PilotRunState,
  PilotStatus,
  PilotTaskEventPayload,
  ProfilesManifest,
  PwaManifestSummary,
  SidebarAppState,
  SiteBoostConfig,
  SpaceRouteEventPayload,
  SplitViewState,
  SystemMetrics,
  Tab,
  TabFolder,
  TabGroup,
  TabMetricsDeltaMap,
  TranslateStatePayload,
  VoiceTranscriptPayload,
  WindowState,
  WorkUpdatedPayload,
  Workspace,
} from '../types';
import type {
  BlockedRequestEvent,
  InlineAutofillRequest,
  PermissionPromptPayload,
  ShieldStats,
  SyncStatus,
  TunnelStatus,
  VaultAddress,
  VaultAutofillStatePayload,
  VaultCardSummary,
  VaultPasswordPromptPayload,
  VaultStatus,
} from '../security-types';

export const IPC_EVENTS = {
  TABS_UPDATED: 'event:tabs-updated',
  TAB_PATCH: 'event:tab-patch',
  GROUPS_UPDATED: 'event:groups-updated',
  WORKSPACES_UPDATED: 'event:workspaces-updated',
  SPLIT_VIEW_UPDATED: 'event:split-view-updated',
  WINDOW_STATE_UPDATED: 'event:window-state-updated',
  MAX_BUTTON_HOVER: 'event:max-button-hover',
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
  AI_INLINE_ACTION: 'event:ai-inline-action',
  SYNC_STATUS_UPDATED: 'event:sync-status-updated',
  GLANCE_UPDATED: 'event:glance-updated',
  PILOT_CHECKPOINT: 'event:pilot-checkpoint',
  PILOT_STATUS_UPDATED: 'event:pilot-status-updated',
  PILOT_STEP_UPDATED: 'event:pilot-step-updated',
  PILOT_TASK_EVENT: 'event:pilot-task-event',
  VOICE_TRANSCRIPT: 'event:voice-transcript',
  WORK_UPDATED: 'event:work-updated',
  PWA_APPS_UPDATED: 'event:pwa-apps-updated',
  MODS_UPDATED: 'event:mods-updated',
  FOLDERS_UPDATED: 'event:folders-updated',
  SPACE_ROUTED: 'event:space-routed',
  SPACE_ROUTE_PROMPT: 'event:space-route-prompt',
  CHROME_THEME_CHANGED: 'event:chrome-theme-changed',
  FULLSCREEN_CHANGED: 'event:fullscreen-changed',
} as const;

export type IpcEventChannel = (typeof IPC_EVENTS)[keyof typeof IPC_EVENTS];

export interface TabPatchEventPayload {
  tabId: string;
  patch: Partial<Omit<Tab, 'id'>>;
  activeTabId?: string | null;
  activeWorkspaceId?: string;
}

export interface MaxButtonHoverPayload {
  hovered: boolean;
  pressed: boolean;
}

export interface AetherEventsAPI {
  tabsUpdated(
    cb: (payload: { tabs: Tab[]; activeTabId: string | null; activeWorkspaceId?: string }) => void
  ): () => void;
  tabPatch?(cb: (payload: TabPatchEventPayload) => void): () => void;
  groupsUpdated(cb: (groups: TabGroup[]) => void): () => void;
  workspacesUpdated(
    cb: (payload: { workspaces: Workspace[]; activeWorkspaceId: string }) => void
  ): () => void;
  splitViewUpdated(cb: (state: SplitViewState) => void): () => void;
  windowStateUpdated(cb: (state: WindowState) => void): () => void;
  maxButtonHover?(cb: (payload: MaxButtonHoverPayload) => void): () => void;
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
  aiInlineAction?(cb: (payload: AiInlineActionPayload) => void): () => void;
  syncStatusUpdated(cb: (status: SyncStatus) => void): () => void;
  glanceUpdated?(cb: (state: GlanceState) => void): () => void;
  foldersUpdated?(cb: (folders: TabFolder[]) => void): () => void;
  modsUpdated?(cb: (mods: AetherModManifest[]) => void): () => void;
  pilotCheckpoint?(cb: (challenge: CheckpointChallenge | null) => void): () => void;
  pilotStatusUpdated?(cb: (status: PilotStatus) => void): () => void;
  pilotStepUpdated?(cb: (state: PilotRunState) => void): () => void;
  pilotTaskEvent?(cb: (payload: PilotTaskEventPayload) => void): () => void;
  voiceTranscript?(cb: (payload: VoiceTranscriptPayload) => void): () => void;
  workUpdated?(cb: (payload: WorkUpdatedPayload) => void): () => void;
  pwaAppsUpdated?(cb: (apps: PwaManifestSummary[]) => void): () => void;
  spaceRouted?(cb: (payload: SpaceRouteEventPayload) => void): () => void;
  spaceRoutePrompt?(cb: (payload: SpaceRouteEventPayload) => void): () => void;
  chromeThemeChanged?(cb: (payload: { theme: string }) => void): () => void;
  fullscreenChanged?(cb: (payload: { fullscreen: boolean }) => void): () => void;
}
