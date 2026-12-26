import {
  IPC_EVENTS,
  type AetherAPI,
  type MaxButtonHoverPayload,
  type TabPatchEventPayload,
} from '@shared/ipc';
import {
  asOptionalString,
  isRecord,
  isString,
  parseTranslateStatePayload,
} from '@shared/ipcValidation';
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
  VoiceTranscriptPayload,
  WindowState,
  WorkUpdatedPayload,
  Workspace,
} from '@shared/types';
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
} from '@shared/security-types';
import type { NativeSubscribeFn } from './core';

export function createNativeEventsDomain(subscribe: NativeSubscribeFn): AetherAPI['on'] {
  return {
    tabsUpdated: (cb) =>
      subscribe<{ tabs: Tab[]; activeTabId: string | null; activeWorkspaceId?: string }>(
        IPC_EVENTS.TABS_UPDATED,
        cb
      ),
    tabPatch: (cb) => subscribe<TabPatchEventPayload>(IPC_EVENTS.TAB_PATCH, cb),
    groupsUpdated: (cb) => subscribe<TabGroup[]>(IPC_EVENTS.GROUPS_UPDATED, cb),
    workspacesUpdated: (cb) =>
      subscribe<{ workspaces: Workspace[]; activeWorkspaceId: string }>(
        IPC_EVENTS.WORKSPACES_UPDATED,
        cb
      ),
    splitViewUpdated: (cb) => subscribe<SplitViewState>(IPC_EVENTS.SPLIT_VIEW_UPDATED, cb),
    windowStateUpdated: (cb) => subscribe<WindowState>(IPC_EVENTS.WINDOW_STATE_UPDATED, cb),
    maxButtonHover: (cb) =>
      subscribe<MaxButtonHoverPayload>(IPC_EVENTS.MAX_BUTTON_HOVER, cb),
    settingsUpdated: (cb) => subscribe<BrowserSettings>(IPC_EVENTS.SETTINGS_UPDATED, cb),
    metricsUpdated: (cb) => subscribe<SystemMetrics>(IPC_EVENTS.METRICS_UPDATED, cb),
    tabMetricsUpdated: (cb) =>
      subscribe<TabMetricsDeltaMap>(IPC_EVENTS.TAB_METRICS_UPDATED, cb),
    downloadsUpdated: (cb) => subscribe<DownloadItem[]>(IPC_EVENTS.DOWNLOADS_UPDATED, cb),
    shieldStatsUpdated: (cb) => subscribe<ShieldStats>(IPC_EVENTS.SHIELD_STATS_UPDATED, cb),
    shieldBlockedRequest: (cb) =>
      subscribe<BlockedRequestEvent>(IPC_EVENTS.SHIELD_BLOCKED_REQUEST, cb),
    findInPageResult: (cb) => subscribe<FindInPageResult>(IPC_EVENTS.FIND_IN_PAGE_RESULT, cb),
    shortcutTriggered: (cb) =>
      subscribe<string | { id?: string }>(IPC_EVENTS.SHORTCUT_TRIGGERED, (raw) => {
        const id = isString(raw) ? raw : isRecord(raw) ? asOptionalString(raw.id) : undefined;
        if (id) {
          cb(id);
        }
      }),
    openCommandPalette: (cb) =>
      subscribe<{ source?: string } | undefined>(IPC_EVENTS.OPEN_COMMAND_PALETTE, cb),
    zapperSelected: (cb) =>
      subscribe<{
        tabId: string;
        origin: string;
        selector: string;
        stopped?: boolean;
        config?: SiteBoostConfig;
      }>(IPC_EVENTS.ZAPPER_SELECTED, cb),
    statusBarText: (cb) =>
      subscribe<{ text: string; tabId?: string }>(IPC_EVENTS.STATUS_BAR_TEXT, cb),
    dismissOverlays: (cb) =>
      subscribe<{ keepPersistent?: boolean } | void>(IPC_EVENTS.DISMISS_OVERLAYS, cb),
    translateState: (cb) =>
      subscribe<unknown>(IPC_EVENTS.TRANSLATE_STATE, (raw) => {
        const parsed = parseTranslateStatePayload(raw);
        if (parsed) {
          cb(parsed);
        }
      }),
    vaultStatus: (cb) => subscribe<VaultStatus>(IPC_EVENTS.VAULT_STATUS, cb),
    vaultPasswordPrompt: (cb) =>
      subscribe<VaultPasswordPromptPayload | null>(IPC_EVENTS.VAULT_PASSWORD_PROMPT, cb),
    vaultAutofillState: (cb) =>
      subscribe<VaultAutofillStatePayload>(IPC_EVENTS.VAULT_AUTOFILL_STATE, cb),
    vaultCardsUpdated: (cb) =>
      subscribe<VaultCardSummary[]>(IPC_EVENTS.VAULT_CARDS_UPDATED, cb),
    vaultAddressesUpdated: (cb) =>
      subscribe<VaultAddress[]>(IPC_EVENTS.VAULT_ADDRESSES_UPDATED, cb),
    inlineAutofillRequested: (cb) =>
      subscribe<InlineAutofillRequest>(IPC_EVENTS.INLINE_AUTOFILL_REQUESTED, cb),
    extensionsUpdated: (cb) =>
      subscribe<ExtensionsManifest>(IPC_EVENTS.EXTENSIONS_UPDATED, cb),
    profilesUpdated: (cb) => subscribe<ProfilesManifest>(IPC_EVENTS.PROFILES_UPDATED, cb),
    sidebarUpdated: (cb) => subscribe<SidebarAppState>(IPC_EVENTS.SIDEBAR_UPDATED, cb),
    permissionPrompt: (cb) =>
      subscribe<PermissionPromptPayload>(IPC_EVENTS.PERMISSION_PROMPT, cb),
    appUpdateState: (cb) =>
      subscribe<AppUpdateState>(IPC_EVENTS.APP_UPDATE_STATE, cb),
    tunnelStatusChanged: (cb) =>
      subscribe<TunnelStatus>(IPC_EVENTS.TUNNEL_STATUS_CHANGED, cb),
    tabDropPreview: (cb) =>
      subscribe<{ active: boolean; ratio?: number }>(IPC_EVENTS.TAB_DROP_PREVIEW, cb),
    tabUnresponsive: (cb) =>
      subscribe<{ tabId: string; unresponsive?: boolean }>(IPC_EVENTS.TAB_UNRESPONSIVE, cb),
    aiStreamChunk: (cb) => subscribe<AiStreamChunkPayload>(IPC_EVENTS.AI_STREAM_CHUNK, cb),
    aiStreamDone: (cb) => subscribe<AiStreamDonePayload>(IPC_EVENTS.AI_STREAM_DONE, cb),
    aiInlineAction: (cb) => subscribe<AiInlineActionPayload>(IPC_EVENTS.AI_INLINE_ACTION, cb),
    syncStatusUpdated: (cb) => subscribe<SyncStatus>(IPC_EVENTS.SYNC_STATUS_UPDATED, cb),
    glanceUpdated: (cb) => subscribe<GlanceState>(IPC_EVENTS.GLANCE_UPDATED, cb),
    foldersUpdated: (cb) => subscribe<TabFolder[]>(IPC_EVENTS.FOLDERS_UPDATED, cb),
    modsUpdated: (cb) => subscribe<AetherModManifest[]>(IPC_EVENTS.MODS_UPDATED, cb),
    pilotCheckpoint: (cb) =>
      subscribe<CheckpointChallenge | null>(IPC_EVENTS.PILOT_CHECKPOINT, cb),
    pilotStatusUpdated: (cb) => subscribe<PilotStatus>(IPC_EVENTS.PILOT_STATUS_UPDATED, cb),
    pilotStepUpdated: (cb) => subscribe<PilotRunState>(IPC_EVENTS.PILOT_STEP_UPDATED, cb),
    pilotTaskEvent: (cb) => subscribe<PilotTaskEventPayload>(IPC_EVENTS.PILOT_TASK_EVENT, cb),
    voiceTranscript: (cb) => subscribe<VoiceTranscriptPayload>(IPC_EVENTS.VOICE_TRANSCRIPT, cb),
    workUpdated: (cb) => subscribe<WorkUpdatedPayload>(IPC_EVENTS.WORK_UPDATED, cb),
    pwaAppsUpdated: (cb) => subscribe<PwaManifestSummary[]>(IPC_EVENTS.PWA_APPS_UPDATED, cb),
    spaceRouted: (cb) => subscribe<SpaceRouteEventPayload>(IPC_EVENTS.SPACE_ROUTED, cb),
    spaceRoutePrompt: (cb) =>
      subscribe<SpaceRouteEventPayload>(IPC_EVENTS.SPACE_ROUTE_PROMPT, cb),
    chromeThemeChanged: (cb) =>
      subscribe<{ theme: string }>(IPC_EVENTS.CHROME_THEME_CHANGED, cb),
    fullscreenChanged: (cb) =>
      subscribe<{ fullscreen: boolean }>(IPC_EVENTS.FULLSCREEN_CHANGED, cb),
  };
}
