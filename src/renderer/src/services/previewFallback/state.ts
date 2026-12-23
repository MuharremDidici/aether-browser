/// <reference types="vite/client" />
import {
  BOOKMARKS_BAR_FOLDER_ID,
  DEFAULT_SETTINGS,
  DEFAULT_SHIELD_CONFIG,
  DEFAULT_WORKSPACES,
  INTERNAL_NEW_TAB_URL,
  SEARCH_ENGINES,
} from '@shared/constants';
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
  VoiceSessionState,
  VoiceTranscriptPayload,
  WindowState,
  WorkCanvas,
  WorkExpedition,
  WorkUpdatedPayload,
  Workspace,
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
import { getHostname, hasUnsafeUrlScheme, isSafeNavigationUrl } from '../../utils/format';
import {
  BOOSTS_STORAGE_KEY,
  NOTES_KEY,
  READING_LIST_KEY,
  SESSIONS_STORAGE_KEY,
  readStorageJson,
} from '../nativeTransport';

export type PreviewSyncStatus = SyncStatus & { byocPath?: string };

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

export function logPreviewDebug(scope: string, err: unknown): void {
  if (typeof import.meta !== 'undefined' && import.meta.env?.DEV) {
    console.debug('[previewFallback]', scope, err);
  }
}

export function normalizeForgetfulDomain(input: string): string {
  const trimmed = input.trim().toLowerCase();
  if (!trimmed) return '';
  try {
    const candidate = trimmed.includes('://') ? trimmed : `https://${trimmed}`;
    return new URL(candidate).hostname.toLowerCase();
  } catch {
    return trimmed.split('/')[0]?.split(':')[0] ?? '';
  }
}

export function resolveNavigationTarget(input: string, settings: BrowserSettings): string {
  const trimmed = input.trim();
  if (!trimmed) return INTERNAL_NEW_TAB_URL;
  if (hasUnsafeUrlScheme(trimmed)) {
    return INTERNAL_NEW_TAB_URL;
  }
  if (isSafeNavigationUrl(trimmed)) {
    return trimmed;
  }
  if (
    !/\s/.test(trimmed) &&
    (/^localhost(:\d+)?(\/.*)?$/i.test(trimmed) ||
      /^\d{1,3}(\.\d{1,3}){3}(:\d+)?(\/.*)?$/.test(trimmed) ||
      /^[a-z0-9-]+(\.[a-z0-9-]+)+(:[0-9]+)?(\/.*)?$/i.test(trimmed))
  ) {
    return `https://${trimmed}`;
  }
  const engine =
    settings.customSearchEngines.find((e) => e.id === settings.defaultSearchEngineId) ??
    SEARCH_ENGINES.find((e) => e.id === settings.defaultSearchEngineId) ??
    SEARCH_ENGINES[0];
  if (!engine) return `https://duckduckgo.com/?q=${encodeURIComponent(trimmed)}`;
  const encoded = encodeURIComponent(trimmed);
  return engine.searchUrl.includes('{query}')
    ? engine.searchUrl.replace('{query}', encoded)
    : `${engine.searchUrl}${encoded}`;
}

export function clamp(val: number, min: number, max: number): number {
  if (!Number.isFinite(val)) return min;
  return Math.min(max, Math.max(min, val));
}

export function normalizeTunnelMode(mode: unknown): TunnelMode {
  if (mode === 'doh' || mode === 'fast-dpi' || mode === 'tor' || mode === 'proxy' || mode === 'off') {
    return mode;
  }
  return 'off';
}

export function sanitizeCustomProxyUrl(raw: unknown): string {
  if (typeof raw !== 'string') return '';
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 512 || /[\r\n\0\s]/.test(trimmed)) return '';
  try {
    const parsed = new URL(trimmed);
    const scheme = parsed.protocol.replace(/:$/, '').toLowerCase();
    if (!['socks5', 'socks5h', 'http', 'https'].includes(scheme)) return '';
    if (!parsed.hostname) return '';
    if (parsed.port === '0') return '';
    return trimmed;
  } catch {
    return '';
  }
}

export function formatRedactedProxyDisplay(raw: string): string {
  const clean = sanitizeCustomProxyUrl(raw);
  if (!clean) return '';
  try {
    const parsed = new URL(clean);
    const scheme =
      parsed.protocol.replace(/:$/, '').toLowerCase() === 'socks5h'
        ? 'socks5'
        : parsed.protocol.replace(/:$/, '').toLowerCase();
    const defaultPort = scheme === 'socks5' ? '1080' : scheme === 'https' ? '443' : '8080';
    return `${scheme}://${parsed.hostname}:${parsed.port || defaultPort}`;
  } catch {
    return '';
  }
}

export function detectCardBrand(cardNumber: string): string {
  const digits = cardNumber.replace(/\D/g, '');
  if (digits.startsWith('4')) return 'Visa';
  if (digits.startsWith('34') || digits.startsWith('37')) return 'Amex';
  if (digits.startsWith('6011') || digits.startsWith('65')) return 'Discover';
  const two = Number(digits.slice(0, 2));
  const four = Number(digits.slice(0, 4));
  if ((two >= 51 && two <= 55) || (four >= 2221 && four <= 2720)) return 'Mastercard';
  return 'Card';
}

export function sanitizeTorBridges(raw: unknown): string[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .filter((v): v is string => typeof v === 'string')
    .map((s) => s.trim())
    .filter((s) => s.length > 0 && s.length <= 512 && !/[\r\n\0]/.test(s))
    .slice(0, 64);
}

export function sanitizeTunnelConfig(cfg: TunnelConfig): TunnelConfig {
  const cc = typeof cfg.torExitCountry === 'string' ? cfg.torExitCountry.trim().toUpperCase() : '';
  return {
    mode: normalizeTunnelMode(cfg.mode),
    autoConnectOnStart: Boolean(cfg.autoConnectOnStart),
    dpiSplitSni: Boolean(cfg.dpiSplitSni),
    dpiChunkSize: Math.round(clamp(Number(cfg.dpiChunkSize), 1, 32)),
    blockLanInTor: Boolean(cfg.blockLanInTor),
    torExitCountry: /^[A-Z]{2}$/.test(cc) ? cc : '',
    customProxyUrl: sanitizeCustomProxyUrl(cfg.customProxyUrl),
    ...(cfg.torBridges !== undefined ? { torBridges: sanitizeTorBridges(cfg.torBridges) } : {}),
    ...(cfg.torEphemeralPrivate !== undefined
      ? { torEphemeralPrivate: Boolean(cfg.torEphemeralPrivate) }
      : {}),
  };
}

export function previewInternalTitle(url: string): string {
  const route = (url.replace(/^aether:\/\//i, '').split(/[/?#]/)[0] ?? '').toLowerCase();
  if (route === 'settings') return 'Settings';
  if (route === 'bookmarks') return 'Bookmarks';
  if (route === 'history') return 'History';
  if (route === 'downloads') return 'Downloads';
  if (route === 'vault') return 'Password Vault';
  if (route === 'performance') return 'Performance';
  if (route === 'extensions') return 'Extensions';
  if (route === 'profiles') return 'Profiles';
  if (route === 'work') return 'Aether Work';
  if (route === 'error') return 'Page Error';
  return 'New Tab';
}

export function previewTitleForUrl(url: string): string {
  if (url.startsWith('aether://')) return previewInternalTitle(url);
  return getHostname(url) || url;
}

export function createInitialPreviewState(): PreviewFallbackState {
  let idSeq = 0;
  const nextId = (prefix: string) => `${prefix}-${Date.now()}-${++idSeq}`;
  const workspaces: Workspace[] = structuredClone(DEFAULT_WORKSPACES);
  const activeWorkspaceId = workspaces[0]?.id ?? 'ws-default';
  const shieldConfig: ShieldConfig = structuredClone(DEFAULT_SHIELD_CONFIG);
  const tunnelConfig: TunnelConfig = {
    mode: 'off',
    autoConnectOnStart: false,
    dpiSplitSni: true,
    dpiChunkSize: 2,
    blockLanInTor: true,
    torExitCountry: '',
    customProxyUrl: '',
  };
  const settings: BrowserSettings = {
    ...structuredClone(DEFAULT_SETTINGS),
    tunnel: { ...tunnelConfig },
  };
  const tabs: Tab[] = [
    {
      id: 'tab-preview-1',
      url: INTERNAL_NEW_TAB_URL,
      title: 'New Tab',
      favicon: '',
      isLoading: false,
      canGoBack: false,
      canGoForward: false,
      isPinned: false,
      isMuted: false,
      isAudible: false,
      isHibernated: false,
      groupId: null,
      workspaceId: activeWorkspaceId,
      memoryKB: 24576,
      cpuPercent: 0.1,
      lastActiveAt: Date.now(),
      isPrivate: false,
      zoomFactor: 1,
      blockedCount: 0,
    },
  ];
  const listeners: PreviewListeners = {
    tabs: new Set(),
    groups: new Set(),
    folders: new Set(),
    workspaces: new Set(),
    split: new Set(),
    glance: new Set(),
    mods: new Set(),
    pwaApps: new Set(),
    spaceRouted: new Set(),
    spaceRoutePrompt: new Set(),
    pilotCheckpoint: new Set(),
    pilotStatus: new Set(),
    pilotStepUpdated: new Set(),
    pilotTaskEvent: new Set(),
    voiceTranscript: new Set(),
    workUpdated: new Set(),
    window: new Set(),
    settings: new Set(),
    metrics: new Set(),
    tabMetrics: new Set(),
    downloads: new Set(),
    shieldStats: new Set(),
    tunnelStatus: new Set(),
    vaultStatus: new Set(),
    vaultCards: new Set(),
    vaultAddresses: new Set(),
    inlineAutofill: new Set(),
    extensions: new Set(),
    profiles: new Set(),
    sidebar: new Set(),
    aiStreamChunk: new Set(),
    aiStreamDone: new Set(),
    aiInlineAction: new Set(),
    syncStatus: new Set(),
    openCommandPalette: new Set(),
    zapperSelected: new Set(),
  };

  const notesText = (() => {
    try {
      return typeof localStorage !== 'undefined' ? localStorage.getItem(NOTES_KEY) ?? '' : '';
    } catch (err) {
      logPreviewDebug('notes.read', err);
      return '';
    }
  })();

  const state: PreviewFallbackState = {
    nextId,
    settings,
    workspaces,
    activeWorkspaceId,
    tabGroups: [],
    tabFolders: [],
    glanceState: {
      open: false,
      url: null,
      title: null,
      sourceTabId: null,
      workspaceId: null,
      loading: false,
    },
    modsList: [],
    installedPwas: [],
    pilotPosture: settings.aiPosture ?? 'pure',
    pendingCheckpoint: null,
    pilotMemories: [],
    pilotRuns: new Map(),
    pilotSkills: [
      {
        id: 'compare-tabs',
        name: 'Compare Open Tabs',
        description: 'Synthesize a cited comparison matrix across selected tabs.',
        version: '1.0.0',
        maxSteps: 8,
        allowedTools: ['list_tabs', 'read_ax_tree'],
        promptTemplate: 'Compare the open tabs for: {{goal}}',
        requiredPosture: 'assist',
        minTierOverride: 0,
        builtIn: true,
      },
      {
        id: 'research-brief',
        name: 'Research Brief',
        description: 'Compile a structured summary brief with verified citations.',
        version: '1.0.0',
        maxSteps: 8,
        allowedTools: ['list_tabs', 'read_ax_tree'],
        promptTemplate: 'Write a cited research brief for: {{goal}}',
        requiredPosture: 'assist',
        minTierOverride: 0,
        builtIn: true,
      },
      {
        id: 'page-audit',
        name: 'Page Audit',
        description: 'Inspect the active page accessibility tree and layout.',
        version: '1.0.0',
        maxSteps: 6,
        allowedTools: ['read_ax_tree', 'screenshot'],
        promptTemplate: 'Audit the current page for: {{goal}}',
        requiredPosture: 'assist',
        minTierOverride: 0,
        builtIn: true,
      },
      {
        id: 'form-helper',
        name: 'Form Helper',
        description: 'Assist with filling forms using checkpoint confirmation.',
        version: '1.0.0',
        maxSteps: 8,
        allowedTools: ['read_ax_tree', 'click', 'type_text'],
        promptTemplate: 'Help complete the form for: {{goal}}',
        requiredPosture: 'pilot',
        minTierOverride: 2,
        builtIn: true,
      },
    ],
    workExpeditions: [],
    workCanvases: new Map(),
    activeWorkExpeditionId: null,
    scheduledTasks: [],
    voiceState: {
      enabled: false,
      modelId: 'ggml-base.en.bin',
      capturing: false,
      localOnly: true,
      modelInstalled: false,
      binaryAvailable: false,
      modelPath: null,
      lastTranscript: null,
      error: null,
    },
    closedTabs: [],
    tabs,
    activeTabId: tabs[0]?.id ?? null,
    splitView: {
      enabled: false,
      leftTabId: null,
      rightTabId: null,
      activePane: 'left',
      ratio: 0.5,
    },
    windowState: {
      isMaximized: false,
      isFullScreen: false,
      isFocused: true,
      width: 1280,
      height: 800,
    },
    bookmarks: [
      {
        id: 'bm-1',
        title: 'GitHub',
        url: 'https://github.com',
        folder: BOOKMARKS_BAR_FOLDER_ID,
        createdAt: Date.now() - 86400000,
      },
      {
        id: 'bm-2',
        title: 'MDN Web Docs',
        url: 'https://developer.mozilla.org',
        folder: BOOKMARKS_BAR_FOLDER_ID,
        createdAt: Date.now() - 43200000,
      },
    ],
    history: [
      {
        id: 'h-1',
        url: 'https://github.com',
        title: 'GitHub',
        visitCount: 5,
        lastVisitedAt: Date.now() - 300_000,
      },
    ],
    downloads: [],
    shieldConfig,
    tunnelConfig,
    tunnelStatus: {
      mode: 'off',
      state: 'off',
      proxyPort: 0,
      torBootstrapPercent: 0,
      torStatusText: 'Off',
      activeConnections: 0,
      bytesProxied: 0,
      dohProvider: shieldConfig.dohProvider || 'cloudflare',
      lastError: null,
      dohEnabled: Boolean(shieldConfig.dohEnabled),
      dohCustomUrl: shieldConfig.dohCustomUrl || '',
      dohQueriesTotal: 0,
      dohCacheHits: 0,
      dohLastLatencyMs: null,
      blockedLeaks: 0,
      torCircuitGeneration: 0,
      torEngine: 'arti-embedded',
      dpiActive: false,
      torExitCountry: '',
      customProxyDisplay: '',
      onionSupported: true,
      firstPartyIsolation: true,
      torBridges: [],
      torEphemeralPrivate: false,
      quicDirect: true,
    },
    shieldStats: {
      totalBlocked: 0,
      adBlockCount: 0,
      trackerBlockCount: 0,
      cryptominerBlockCount: 0,
      malwareBlockCount: 0,
      httpsUpgrades: 0,
      trackingParamsStripped: 0,
      popupsBlocked: 0,
      cookieBannersBlocked: 0,
      estimatedBytesSaved: 0,
      estimatedTimeSavedMs: 0,
      perTabBlocked: {},
    },
    permissions: [],
    vaultInitialized: false,
    vaultUnlocked: false,
    vaultMasterPassword: '',
    vaultProtectionMode: 'none',
    vaultRecoveryKey: '',
    vaultRequireVerifyOnReveal: false,
    vaultHelloEnabled: false,
    vaultHelloClearOnLock: false,
    vaultAutoLockMinutes: settings.vaultAutoLockMinutes ?? 15,
    vaultEntries: [],
    vaultCards: [],
    vaultAddresses: [],
    extensionsList: [],
    profilesManifest: {
      activeProfileId: 'default',
      profiles: [
        {
          id: 'default',
          name: 'Default',
          avatarColor: '#6366f1',
          avatarEmoji: '🌐',
          createdAt: Date.now(),
          lastUsedAt: Date.now(),
        },
      ],
    },
    sidebarAppState: {
      open: false,
      appId: null,
      url: null,
      width: 360,
    },
    telemetryActive: false,
    boostsMap: readStorageJson(BOOSTS_STORAGE_KEY, {}),
    readingList: readStorageJson(READING_LIST_KEY, []),
    notesText,
    sessions: readStorageJson(SESSIONS_STORAGE_KEY, []),
    filterListsState: {
      totalRules: 140500,
      lists: [
        { id: 'easylist', name: 'EasyList', ruleCount: 68420, enabled: true },
        { id: 'easyprivacy', name: 'EasyPrivacy', ruleCount: 24180, enabled: true },
        { id: 'ublock-filters', name: 'uBlock Filters', ruleCount: 34120, enabled: true },
        { id: 'ublock-quick-fixes', name: 'uBlock Quick Fixes', ruleCount: 1420, enabled: true },
        { id: 'adguard-turkish', name: 'AdGuard Turkish', ruleCount: 8640, enabled: true },
        { id: 'peter-lowe', name: "Peter Lowe's List", ruleCount: 3720, enabled: true },
      ],
    },
    syncStatus: {
      configured: false,
      deviceId: 'preview-device-1',
      namespaceId: null,
      revision: 0,
      collections: {
        bookmarks: true,
        settings: true,
        workspaces: true,
        readingList: true,
      },
      endpointUrl: null,
      hasBearerToken: false,
      lastSyncAt: null,
      lastError: null,
      syncing: false,
    },
    activeAiStreams: new Map(),
    zoomByOrigin: new Map(),
    listeners,
    emitTabs: () =>
      listeners.tabs.forEach((cb) =>
        cb({
          tabs: [...state.tabs],
          activeTabId: state.activeTabId,
          activeWorkspaceId: state.activeWorkspaceId,
        })
      ),
    emitGroups: () => listeners.groups.forEach((cb) => cb([...state.tabGroups])),
    emitFolders: () => listeners.folders.forEach((cb) => cb([...state.tabFolders])),
    emitWorkspaces: () =>
      listeners.workspaces.forEach((cb) =>
        cb({ workspaces: [...state.workspaces], activeWorkspaceId: state.activeWorkspaceId })
      ),
    emitSplit: () => listeners.split.forEach((cb) => cb({ ...state.splitView })),
    emitGlance: () => listeners.glance.forEach((cb) => cb({ ...state.glanceState })),
    emitMods: () => listeners.mods.forEach((cb) => cb([...state.modsList])),
    emitPwaApps: () => listeners.pwaApps.forEach((cb) => cb([...state.installedPwas])),
    getPilotStatusSnapshot: () => ({
      posture: state.pilotPosture,
      dormant: state.pilotPosture === 'pure',
      activeSubprocessCount: 0,
      activeExpeditions: 0,
      pendingCheckpoint: state.pendingCheckpoint,
    }),
    emitPilotStatus: () => {
      const snap = state.getPilotStatusSnapshot();
      listeners.pilotStatus.forEach((cb) => cb(snap));
    },
    emitSettings: () => listeners.settings.forEach((cb) => cb({ ...state.settings })),
    emitTunnelStatus: () => listeners.tunnelStatus.forEach((cb) => cb({ ...state.tunnelStatus })),
    getVaultStatusSnapshot: () => ({
      initialized: state.vaultInitialized,
      unlocked: state.vaultUnlocked,
      entryCount: state.vaultEntries.length,
      usesSafeStorage: false,
      autoLockMinutes: state.vaultAutoLockMinutes,
      helloAvailable: true,
      helloEnabled: state.vaultInitialized && state.vaultHelloEnabled,
      protectionMode: state.vaultProtectionMode,
      hasMasterPassword: state.vaultInitialized && state.vaultProtectionMode === 'master-password',
      requireVerifyOnReveal: state.vaultRequireVerifyOnReveal,
      cardsCount: state.vaultCards.length,
      addressesCount: state.vaultAddresses.length,
      passkeysCount: 0,
      notesCount: state.vaultEntries.filter((e) => e.category === 'note').length,
    }),
    emitVaultStatus: () => {
      const status = state.getVaultStatusSnapshot();
      listeners.vaultStatus.forEach((cb) => cb(status));
    },
    summarizeCards: () => state.vaultCards.map(({ cardNumber: _n, cvc: _c, ...summary }) => summary),
    emitVaultCards: () => {
      const summaries = state.summarizeCards();
      listeners.vaultCards.forEach((cb) => cb(summaries));
    },
    emitVaultAddresses: () => {
      const list = state.vaultAddresses.map((a) => ({ ...a }));
      listeners.vaultAddresses.forEach((cb) => cb(list));
    },
    emitExtensions: () => {
      const manifest: ExtensionsManifest = {
        extensions: state.extensionsList.map((e) => ({ ...e })),
      };
      listeners.extensions.forEach((cb) => cb(manifest));
    },
    emitProfiles: () => {
      const manifest: ProfilesManifest = {
        activeProfileId: state.profilesManifest.activeProfileId,
        profiles: state.profilesManifest.profiles.map((p) => ({ ...p })),
      };
      listeners.profiles.forEach((cb) => cb(manifest));
    },
    emitSidebar: () => listeners.sidebar.forEach((cb) => cb({ ...state.sidebarAppState })),
    emitSyncStatus: () => listeners.syncStatus.forEach((cb) => cb({ ...state.syncStatus })),
    applyTunnelModeState: (mode: TunnelMode) => {
      const valid = normalizeTunnelMode(mode);
      state.tunnelConfig = { ...state.tunnelConfig, mode: valid };
      state.settings = { ...state.settings, tunnel: { ...state.tunnelConfig } };
      if (valid === 'off') {
        state.tunnelStatus = {
          ...state.tunnelStatus,
          mode: 'off',
          state: 'off',
          proxyPort: 0,
          torBootstrapPercent: 0,
          torStatusText: 'Off',
          lastError: null,
          dpiActive: false,
          quicDirect: true,
        };
      } else if (valid === 'doh') {
        state.tunnelStatus = {
          ...state.tunnelStatus,
          mode: 'doh',
          state: 'connected',
          proxyPort: 49152,
          torBootstrapPercent: 0,
          torStatusText: 'Encrypted DNS (DoH) active',
          lastError: null,
          dohEnabled: true,
          dohQueriesTotal: (state.tunnelStatus.dohQueriesTotal ?? 0) + 1,
          dohLastLatencyMs: 18,
          dpiActive: false,
          quicDirect: false,
        };
      } else if (valid === 'fast-dpi') {
        state.tunnelStatus = {
          ...state.tunnelStatus,
          mode: 'fast-dpi',
          state: 'connected',
          proxyPort: 49152,
          torBootstrapPercent: 0,
          torStatusText: 'Fast DPI active',
          lastError: null,
          dohEnabled: true,
          dohQueriesTotal: (state.tunnelStatus.dohQueriesTotal ?? 0) + 1,
          dohLastLatencyMs: 22,
          dpiActive: Boolean(state.tunnelConfig.dpiSplitSni),
          quicDirect: false,
        };
      } else if (valid === 'proxy') {
        const display = formatRedactedProxyDisplay(state.tunnelConfig.customProxyUrl ?? '');
        state.tunnelStatus = {
          ...state.tunnelStatus,
          mode: 'proxy',
          state: display ? 'connected' : 'error',
          proxyPort: 49152,
          torBootstrapPercent: 0,
          torStatusText: display ? `Custom proxy (${display})` : 'Proxy URL required',
          lastError: display ? null : 'Configure a valid SOCKS5 or HTTP/HTTPS proxy URL',
          dpiActive: false,
          customProxyDisplay: display,
          quicDirect: false,
        };
      } else {
        state.tunnelStatus = {
          ...state.tunnelStatus,
          mode: 'tor',
          state: 'connected',
          proxyPort: 49152,
          torBootstrapPercent: 100,
          torStatusText: 'Tor circuit ready (preview)',
          lastError: null,
          torCircuitGeneration: Math.max(1, state.tunnelStatus.torCircuitGeneration ?? 0),
          torEngine: 'arti-embedded',
          dpiActive: false,
          quicDirect: false,
        };
      }
      state.tunnelStatus = {
        ...state.tunnelStatus,
        onionSupported: true,
        firstPartyIsolation: true,
        torBridges: [...(state.tunnelConfig.torBridges ?? [])],
        torEphemeralPrivate: Boolean(state.tunnelConfig.torEphemeralPrivate),
      };
      state.emitTunnelStatus();
    },
    recordPreviewHistory: (url, title, workspaceId, isPrivate) => {
      if (isPrivate || !/^https?:\/\//i.test(url)) return;
      const now = Date.now();
      const existingIdx = state.history.findIndex(
        (h) => h.url === url && h.workspaceId === workspaceId
      );
      const existing = existingIdx !== -1 ? state.history[existingIdx] : undefined;
      if (existing) {
        state.history = [
          {
            ...existing,
            title: title || existing.title,
            visitCount: existing.visitCount + 1,
            lastVisitedAt: now,
          },
          ...state.history.filter((_, i) => i !== existingIdx),
        ];
      } else {
        state.history = [
          {
            id: nextId('hist'),
            url,
            title: title || getHostname(url) || url,
            favicon: '',
            visitCount: 1,
            lastVisitedAt: now,
            workspaceId,
          },
          ...state.history,
        ].slice(0, 500);
      }
    },
    getMetrics: () => ({
      timestamp: Date.now(),
      totalCpuPercent: 0.2,
      totalMemoryMB: 48,
      gpuMemoryMB: 8,
      gpuCpuPercent: 0.1,
      gpuVramMB: 8,
      gpuUsagePct: 0.4,
      gpuAdapterName: 'Preview Virtual GPU',
      activeTabCount: state.tabs.filter((t) => !t.isHibernated).length,
      hibernatedTabCount: state.tabs.filter((t) => t.isHibernated).length,
      estimatedMemorySavedMB: state.tabs.filter((t) => t.isHibernated).length * 95,
      estimatedCpuSavedPercent: state.tabs.filter((t) => t.isHibernated).length * 1.4,
      ecoMode: state.settings.eco.mode,
      processes: [
        { pid: 1001, type: 'Browser', name: 'Aether Native Host (Rust)', cpuPercent: 0.1, memoryKB: 18000 },
        { pid: 1002, type: 'GPU', name: 'WebView2 Compositor', cpuPercent: 0.1, memoryKB: 8400 },
        ...state.tabs
          .filter((t) => !t.isHibernated)
          .map((t, i) => ({
            pid: 2000 + i,
            type: 'Tab',
            name: t.title || t.url,
            cpuPercent: t.cpuPercent,
            memoryKB: t.memoryKB,
            tabId: t.id,
            tabTitle: t.title,
          })),
      ],
    }),
    buildPreviewScreenshot: (mode = 'visible', clip) => {
      const width =
        mode === 'region' && clip ? Math.max(1, Math.round(clip.width)) : state.windowState.width;
      const height =
        mode === 'region' && clip
          ? Math.max(1, Math.round(clip.height))
          : mode === 'full'
            ? state.windowState.height * 2
            : state.windowState.height;
      const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}"><rect width="100%" height="100%" fill="#0f1118"/><rect x="8" y="8" width="${Math.max(1, width - 16)}" height="${Math.max(1, height - 16)}" rx="10" fill="none" stroke="#6366f1" stroke-width="2"/><text x="50%" y="50%" dominant-baseline="middle" text-anchor="middle" fill="#f1f5f9" font-family="sans-serif" font-size="14">${mode} ${width}x${height}</text></svg>`;
      const dataUrl = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
      return {
        ok: true,
        mode,
        dataUrl,
        width,
        height,
        savedPath: `preview-${mode}-${width}x${height}.png`,
      };
    },
  };
  return state;
}
