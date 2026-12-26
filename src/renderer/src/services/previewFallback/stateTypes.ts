/// <reference types="vite/client" />
import type {
  AetherModManifest,
  AiInlineActionPayload,
  AiPosture,
  AiStreamChunkPayload,
  AiStreamDonePayload,
  Bookmark,
  BrowserSettings,
  CheckpointChallenge,
  ClosedTabEntry,
  DownloadItem,
  ExtensionsManifest,
  FilterListsStatus,
  GlanceState,
  HistoryEntry,
  InstalledExtension,
  MemoryFact,
  PilotRunState,
  PilotSkillManifest,
  PilotStatus,
  PilotTaskEventPayload,
  ProfilesManifest,
  PwaManifestSummary,
  ReadingListItem,
  ScheduledPilotTask,
  ScreenshotClip,
  ScreenshotMode,
  ScreenshotResult,
  SessionSnapshot,
  SidebarAppState,
  SiteBoostConfig,
  SpaceRouteEventPayload,
  SplitViewState,
  SystemMetrics,
  Tab,
  TabFolder,
  TabGroup,
  TabMetricsDeltaMap,
  VaultApiSecretSummary,
  VaultPasskeySummary,
  VaultSshKeySummary,
  VoiceSessionState,
  VoiceTranscriptPayload,
  WindowState,
  WorkCanvas,
  WorkExpedition,
  WorkUpdatedPayload,
  Workspace,
  WorkspaceTunnelLane,
} from '@shared/types';
import type {
  InlineAutofillRequest,
  ShieldConfig,
  ShieldStats,
  SitePermissionRecord,
  SyncStatus,
  TunnelConfig,
  TunnelMode,
  TunnelStatus,
  VaultAddress,
  VaultCard,
  VaultCardSummary,
  VaultEntry,
  VaultProtectionMode,
  VaultStatus,
} from '@shared/security-types';

export type PreviewSyncStatus = SyncStatus & { byocPath?: string };

export interface StoredPreviewSshKey extends VaultSshKeySummary {
  privateKey?: string;
}

export interface StoredPreviewApiSecret extends VaultApiSecretSummary {
  value: string;
  notes?: string;
}

export interface ActiveAiStreamEntry {
  timer: ReturnType<typeof setTimeout> | null;
  fullText: string;
  provider: string;
  model: string;
  cancelled: boolean;
}

export interface PreviewListeners {
  tabs: Set<(p: { tabs: Tab[]; activeTabId: string | null; activeWorkspaceId?: string }) => void>;
  groups: Set<(g: TabGroup[]) => void>;
  folders: Set<(f: TabFolder[]) => void>;
  workspaces: Set<(p: { workspaces: Workspace[]; activeWorkspaceId: string }) => void>;
  split: Set<(s: SplitViewState) => void>;
  glance: Set<(g: GlanceState) => void>;
  mods: Set<(m: AetherModManifest[]) => void>;
  pwaApps: Set<(apps: PwaManifestSummary[]) => void>;
  spaceRouted: Set<(p: SpaceRouteEventPayload) => void>;
  spaceRoutePrompt: Set<(p: SpaceRouteEventPayload) => void>;
  chromeThemeChanged: Set<(p: { theme: string }) => void>;
  fullscreenChanged: Set<(p: { fullscreen: boolean }) => void>;
  pilotCheckpoint: Set<(c: CheckpointChallenge | null) => void>;
  pilotStatus: Set<(s: PilotStatus) => void>;
  pilotStepUpdated: Set<(s: PilotRunState) => void>;
  pilotTaskEvent: Set<(p: PilotTaskEventPayload) => void>;
  voiceTranscript: Set<(p: VoiceTranscriptPayload) => void>;
  workUpdated: Set<(p: WorkUpdatedPayload) => void>;
  window: Set<(s: WindowState) => void>;
  settings: Set<(s: BrowserSettings) => void>;
  metrics: Set<(m: SystemMetrics) => void>;
  tabMetrics: Set<(m: TabMetricsDeltaMap) => void>;
  downloads: Set<(d: DownloadItem[]) => void>;
  shieldStats: Set<(s: ShieldStats) => void>;
  tunnelStatus: Set<(s: TunnelStatus) => void>;
  vaultStatus: Set<(s: VaultStatus) => void>;
  vaultCards: Set<(c: VaultCardSummary[]) => void>;
  vaultAddresses: Set<(a: VaultAddress[]) => void>;
  inlineAutofill: Set<(p: InlineAutofillRequest) => void>;
  extensions: Set<(m: ExtensionsManifest) => void>;
  profiles: Set<(m: ProfilesManifest) => void>;
  sidebar: Set<(s: SidebarAppState) => void>;
  aiStreamChunk: Set<(p: AiStreamChunkPayload) => void>;
  aiStreamDone: Set<(p: AiStreamDonePayload) => void>;
  aiInlineAction: Set<(p: AiInlineActionPayload) => void>;
  syncStatus: Set<(s: SyncStatus) => void>;
  openCommandPalette: Set<(p?: { source?: string }) => void>;
  zapperSelected: Set<
    (p: {
      tabId: string;
      origin: string;
      selector: string;
      stopped?: boolean;
      config?: SiteBoostConfig;
    }) => void
  >;
}

export interface PreviewFallbackState {
  nextId: (prefix: string) => string;
  settings: BrowserSettings;
  workspaces: Workspace[];
  activeWorkspaceId: string;
  workspaceLanes: Map<string, WorkspaceTunnelLane>;
  tabGroups: TabGroup[];
  tabFolders: TabFolder[];
  glanceState: GlanceState;
  modsList: AetherModManifest[];
  installedPwas: PwaManifestSummary[];
  pilotPosture: AiPosture;
  pendingCheckpoint: CheckpointChallenge | null;
  pilotMemories: MemoryFact[];
  pilotRuns: Map<string, PilotRunState>;
  pilotSkills: PilotSkillManifest[];
  scheduledTasks: ScheduledPilotTask[];
  voiceState: VoiceSessionState;
  workExpeditions: WorkExpedition[];
  workCanvases: Map<string, WorkCanvas>;
  activeWorkExpeditionId: string | null;
  closedTabs: ClosedTabEntry[];
  tabs: Tab[];
  activeTabId: string | null;
  splitView: SplitViewState;
  windowState: WindowState;
  bookmarks: Bookmark[];
  history: HistoryEntry[];
  downloads: DownloadItem[];
  shieldConfig: ShieldConfig;
  tunnelConfig: TunnelConfig;
  tunnelStatus: TunnelStatus;
  shieldStats: ShieldStats;
  permissions: SitePermissionRecord[];
  vaultInitialized: boolean;
  vaultUnlocked: boolean;
  vaultMasterPassword: string;
  vaultProtectionMode: VaultProtectionMode;
  vaultRecoveryKey: string;
  vaultRequireVerifyOnReveal: boolean;
  vaultHelloEnabled: boolean;
  vaultHelloClearOnLock: boolean;
  vaultAutoLockMinutes: number;
  vaultEntries: VaultEntry[];
  vaultCards: VaultCard[];
  vaultAddresses: VaultAddress[];
  vaultPasskeys: Map<string, VaultPasskeySummary>;
  vaultSshKeys: Map<string, StoredPreviewSshKey>;
  vaultApiSecrets: Map<string, StoredPreviewApiSecret>;
  extensionsList: InstalledExtension[];
  profilesManifest: ProfilesManifest;
  sidebarAppState: SidebarAppState;
  telemetryActive: boolean;
  boostsMap: Record<string, SiteBoostConfig>;
  readingList: ReadingListItem[];
  notesText: string;
  sessions: SessionSnapshot[];
  filterListsState: FilterListsStatus;
  syncStatus: PreviewSyncStatus;
  activeAiStreams: Map<string, ActiveAiStreamEntry>;
  zoomByOrigin: Map<string, number>;
  listeners: PreviewListeners;
  emitTabs: () => void;
  emitGroups: () => void;
  emitFolders: () => void;
  emitWorkspaces: () => void;
  emitSplit: () => void;
  emitGlance: () => void;
  emitMods: () => void;
  emitPwaApps: () => void;
  emitPilotStatus: () => void;
  emitSettings: () => void;
  emitTunnelStatus: () => void;
  emitVaultStatus: () => void;
  emitVaultCards: () => void;
  emitVaultAddresses: () => void;
  emitExtensions: () => void;
  emitProfiles: () => void;
  emitSidebar: () => void;
  emitSyncStatus: () => void;
  getPilotStatusSnapshot: () => PilotStatus;
  getVaultStatusSnapshot: () => VaultStatus;
  summarizeCards: () => VaultCardSummary[];
  applyTunnelModeState: (mode: TunnelMode) => void;
  recordPreviewHistory: (url: string, title: string, workspaceId: string, isPrivate: boolean) => void;
  getMetrics: () => SystemMetrics;
  buildPreviewScreenshot: (mode?: ScreenshotMode, clip?: ScreenshotClip) => ScreenshotResult;
}
