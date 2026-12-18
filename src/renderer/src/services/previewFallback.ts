import type { AetherAPI, CreateTabOptions } from '@shared/ipc';
import {
  APP_VERSION,
  BOOKMARKS_BAR_FOLDER_ID,
  DEFAULT_SETTINGS,
  DEFAULT_SHIELD_CONFIG,
  DEFAULT_WORKSPACES,
  ECO_MODE_PRESETS,
  INTERNAL_NEW_TAB_URL,
  SEARCH_ENGINES,
  isDefaultOAuthBypassUrl,
} from '@shared/constants';
import type {
  AetherModManifest,
  AiPosture,
  AiStreamChunkPayload,
  AiStreamDonePayload,
  AppInstallStatus,
  AppUpdateState,
  Bookmark,
  BrowserSettings,
  BrowserSnapshot,
  BrowserProfile,
  ByocProvider,
  CheckpointChallenge,
  ClosedTabEntry,
  DownloadItem,
  EcoMode,
  EcoPolicy,
  ExtensionInstallResult,
  ExtensionsManifest,
  FilterListsStatus,
  GlanceState,
  HistoryEntry,
  ImportOptions,
  ImportResult,
  InstalledExtension,
  MemoryFact,
  OmniboxSuggestion,
  PilotBoostResult,
  PilotStatus,
  PilotTidyResult,
  ProfileSwitchResult,
  ProfilesManifest,
  PwaManifestSummary,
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
  VaultPasskeySummary,
  VaultSshKeySummary,
  WindowState,
  Workspace,
} from '@shared/types';
import type {
  ClearBrowsingDataOptions,
  FolderPickResult,
  ForgetfulDomainToggleResult,
  InlineAutofillKind,
  InlineAutofillRequest,
  InlineAutofillResult,
  PasswordGenOptions,
  PermissionDecision,
  PermissionPromptResponsePayload,
  PermissionType,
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
  VaultBreachEntry,
  VaultBreachReport,
  VaultCard,
  VaultCardInput,
  VaultCardSummary,
  VaultCommitPromptResult,
  VaultEntry,
  VaultEntrySummary,
  VaultHealthIssue,
  VaultHealthReport,
  VaultHelloStatus,
  VaultStatus,
  SyncConfigPatch,
  SyncOperationResult,
  SyncSetupResult,
  SyncStatus,
} from '@shared/security-types';
import { getHostname, hasUnsafeUrlScheme, isSafeNavigationUrl } from '../utils/format';
import { normalizeBoostConfig } from './boostUtils';
import {
  BOOSTS_STORAGE_KEY,
  NOTES_KEY,
  READING_LIST_KEY,
  SESSIONS_STORAGE_KEY,
  rangeToMs,
  readStorageJson,
  stripTrackingParamsLocal,
  writeStorageJson,
} from './nativeTransport';

function normalizeForgetfulDomain(input: string): string {
  const trimmed = input.trim().toLowerCase();
  if (!trimmed) return '';
  try {
    const candidate = trimmed.includes('://') ? trimmed : `https://${trimmed}`;
    return new URL(candidate).hostname.toLowerCase();
  } catch {
    return trimmed.split('/')[0]?.split(':')[0] ?? '';
  }
}

function resolveNavigationTarget(input: string, settings: BrowserSettings): string {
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

function clamp(val: number, min: number, max: number): number {
  if (!Number.isFinite(val)) return min;
  return Math.min(max, Math.max(min, val));
}

function normalizeTunnelMode(mode: unknown): TunnelMode {
  if (mode === 'doh' || mode === 'fast-dpi' || mode === 'tor' || mode === 'proxy' || mode === 'off') {
    return mode;
  }
  return 'off';
}

function sanitizeCustomProxyUrl(raw: unknown): string {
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

function formatRedactedProxyDisplay(raw: string): string {
  const clean = sanitizeCustomProxyUrl(raw);
  if (!clean) return '';
  try {
    const parsed = new URL(clean);
    const scheme = parsed.protocol.replace(/:$/, '').toLowerCase() === 'socks5h'
      ? 'socks5'
      : parsed.protocol.replace(/:$/, '').toLowerCase();
    const defaultPort = scheme === 'socks5' ? '1080' : scheme === 'https' ? '443' : '8080';
    return `${scheme}://${parsed.hostname}:${parsed.port || defaultPort}`;
  } catch {
    return '';
  }
}

function detectCardBrand(cardNumber: string): string {
  const digits = cardNumber.replace(/\D/g, '');
  if (digits.startsWith('4')) return 'Visa';
  if (digits.startsWith('34') || digits.startsWith('37')) return 'Amex';
  if (digits.startsWith('6011') || digits.startsWith('65')) return 'Discover';
  const two = Number(digits.slice(0, 2));
  const four = Number(digits.slice(0, 4));
  if ((two >= 51 && two <= 55) || (four >= 2221 && four <= 2720)) return 'Mastercard';
  return 'Card';
}

function sanitizeTorBridges(raw: unknown): string[] {
  if (!Array.isArray(raw)) return [];
  return raw
    .filter((v): v is string => typeof v === 'string')
    .map((s) => s.trim())
    .filter((s) => s.length > 0 && s.length <= 512 && !/[\r\n\0]/.test(s))
    .slice(0, 64);
}

function sanitizeTunnelConfig(cfg: TunnelConfig): TunnelConfig {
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

/**
 * In-memory dev/test preview fallback used only when running outside the native Rust WebView2 host
 * (e.g. `pnpm dev` in a standard browser or Vitest unit tests).
 */
export function createPreviewFallbackAPI(): AetherAPI {
  let idSeq = 0;
  const nextId = (prefix: string) => `${prefix}-${Date.now()}-${++idSeq}`;
  let settings: BrowserSettings = structuredClone(DEFAULT_SETTINGS);
  let workspaces: Workspace[] = structuredClone(DEFAULT_WORKSPACES);
  let activeWorkspaceId = workspaces[0]?.id ?? 'ws-default';
  let tabGroups: TabGroup[] = [];
  let tabFolders: TabFolder[] = [];
  let glanceState: GlanceState = {
    open: false,
    url: null,
    title: null,
    sourceTabId: null,
    workspaceId: null,
    loading: false,
  };
  let modsList: AetherModManifest[] = [];
  let installedPwas: PwaManifestSummary[] = [];
  let pilotPosture: AiPosture = settings.aiPosture ?? 'pure';
  let pendingCheckpoint: CheckpointChallenge | null = null;
  let pilotMemories: MemoryFact[] = [];
  let closedTabs: ClosedTabEntry[] = [];
  let tabs: Tab[] = [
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
  let activeTabId: string | null = tabs[0]?.id ?? null;
  let splitView: SplitViewState = {
    enabled: false,
    leftTabId: null,
    rightTabId: null,
    activePane: 'left',
    ratio: 0.5,
  };
  let windowState: WindowState = {
    isMaximized: false,
    isFullScreen: false,
    isFocused: true,
    width: 1280,
    height: 800,
  };
  let bookmarks: Bookmark[] = [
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
  ];
  let history: HistoryEntry[] = [
    {
      id: 'h-1',
      url: 'https://github.com',
      title: 'GitHub',
      visitCount: 5,
      lastVisitedAt: Date.now() - 300_000,
    },
  ];
  let downloads: DownloadItem[] = [];
  let shieldConfig: ShieldConfig = structuredClone(DEFAULT_SHIELD_CONFIG);
  let tunnelConfig: TunnelConfig = {
    mode: 'off',
    autoConnectOnStart: false,
    dpiSplitSni: true,
    dpiChunkSize: 2,
    blockLanInTor: true,
    torExitCountry: '',
    customProxyUrl: '',
  };
  settings = { ...settings, tunnel: { ...tunnelConfig } };
  let tunnelStatus: TunnelStatus = {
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
  };
  let shieldStats: ShieldStats = {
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
  };
  let permissions: SitePermissionRecord[] = [];
  let vaultInitialized = false;
  let vaultUnlocked = false;
  let vaultMasterPassword = '';
  let vaultHelloEnabled = false;
  let vaultHelloClearOnLock = false;
  let vaultAutoLockMinutes = settings.vaultAutoLockMinutes ?? 15;
  let vaultEntries: VaultEntry[] = [];
  let vaultCards: VaultCard[] = [];
  let vaultAddresses: VaultAddress[] = [];
  let extensionsList: InstalledExtension[] = [];
  let profilesManifest: ProfilesManifest = {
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
  };
  let sidebarAppState: SidebarAppState = {
    open: false,
    appId: null,
    url: null,
    width: 360,
  };
  let telemetryActive = false;
  let boostsMap: Record<string, SiteBoostConfig> = readStorageJson(BOOSTS_STORAGE_KEY, {});
  let readingList: ReadingListItem[] = readStorageJson(READING_LIST_KEY, []);
  let notesText = (() => {
    try {
      return typeof localStorage !== 'undefined' ? localStorage.getItem(NOTES_KEY) ?? '' : '';
    } catch {
      return '';
    }
  })();
  let sessions: SessionSnapshot[] = readStorageJson(SESSIONS_STORAGE_KEY, []);
  let filterListsState: FilterListsStatus = {
    totalRules: 140500,
    lists: [
      { id: 'easylist', name: 'EasyList', ruleCount: 68420, enabled: true },
      { id: 'easyprivacy', name: 'EasyPrivacy', ruleCount: 24180, enabled: true },
      { id: 'ublock-filters', name: 'uBlock Filters', ruleCount: 34120, enabled: true },
      { id: 'ublock-quick-fixes', name: 'uBlock Quick Fixes', ruleCount: 1420, enabled: true },
      { id: 'adguard-turkish', name: 'AdGuard Turkish', ruleCount: 8640, enabled: true },
      { id: 'peter-lowe', name: "Peter Lowe's List", ruleCount: 3720, enabled: true },
    ],
  };

  const previewInternalTitle = (url: string): string => {
    const route = (url.replace(/^aether:\/\//i, '').split(/[/?#]/)[0] ?? '').toLowerCase();
    if (route === 'settings') return 'Settings';
    if (route === 'bookmarks') return 'Bookmarks';
    if (route === 'history') return 'History';
    if (route === 'downloads') return 'Downloads';
    if (route === 'vault') return 'Password Vault';
    if (route === 'performance') return 'Performance';
    if (route === 'extensions') return 'Extensions';
    if (route === 'profiles') return 'Profiles';
    if (route === 'error') return 'Page Error';
    return 'New Tab';
  };

  const previewTitleForUrl = (url: string): string => {
    if (url.startsWith('aether://')) return previewInternalTitle(url);
    return getHostname(url) || url;
  };

  const recordPreviewHistory = (url: string, title: string, workspaceId: string, isPrivate: boolean) => {
    if (isPrivate || !/^https?:\/\//i.test(url)) return;
    const now = Date.now();
    const existingIdx = history.findIndex((h) => h.url === url && h.workspaceId === workspaceId);
    const existing = existingIdx !== -1 ? history[existingIdx] : undefined;
    if (existing) {
      history = [
        {
          ...existing,
          title: title || existing.title,
          visitCount: existing.visitCount + 1,
          lastVisitedAt: now,
        },
        ...history.filter((_, i) => i !== existingIdx),
      ];
    } else {
      history = [
        {
          id: nextId('hist'),
          url,
          title: title || getHostname(url) || url,
          favicon: '',
          visitCount: 1,
          lastVisitedAt: now,
          workspaceId,
        },
        ...history,
      ].slice(0, 500);
    }
  };

  const listeners = {
    tabs: new Set<(p: { tabs: Tab[]; activeTabId: string | null; activeWorkspaceId?: string }) => void>(),
    groups: new Set<(g: TabGroup[]) => void>(),
    folders: new Set<(f: TabFolder[]) => void>(),
    workspaces: new Set<(p: { workspaces: Workspace[]; activeWorkspaceId: string }) => void>(),
    split: new Set<(s: SplitViewState) => void>(),
    glance: new Set<(g: GlanceState) => void>(),
    mods: new Set<(m: AetherModManifest[]) => void>(),
    pwaApps: new Set<(apps: PwaManifestSummary[]) => void>(),
    spaceRouted: new Set<(p: SpaceRouteEventPayload) => void>(),
    spaceRoutePrompt: new Set<(p: SpaceRouteEventPayload) => void>(),
    pilotCheckpoint: new Set<(c: CheckpointChallenge | null) => void>(),
    pilotStatus: new Set<(s: PilotStatus) => void>(),
    window: new Set<(s: WindowState) => void>(),
    settings: new Set<(s: BrowserSettings) => void>(),
    metrics: new Set<(m: SystemMetrics) => void>(),
    tabMetrics: new Set<(m: TabMetricsDeltaMap) => void>(),
    downloads: new Set<(d: DownloadItem[]) => void>(),
    shieldStats: new Set<(s: ShieldStats) => void>(),
    tunnelStatus: new Set<(s: TunnelStatus) => void>(),
    vaultStatus: new Set<(s: VaultStatus) => void>(),
    vaultCards: new Set<(c: VaultCardSummary[]) => void>(),
    vaultAddresses: new Set<(a: VaultAddress[]) => void>(),
    inlineAutofill: new Set<(p: InlineAutofillRequest) => void>(),
    extensions: new Set<(m: ExtensionsManifest) => void>(),
    profiles: new Set<(m: ProfilesManifest) => void>(),
    sidebar: new Set<(s: SidebarAppState) => void>(),
    aiStreamChunk: new Set<(p: AiStreamChunkPayload) => void>(),
    aiStreamDone: new Set<(p: AiStreamDonePayload) => void>(),
    syncStatus: new Set<(s: SyncStatus) => void>(),
    openCommandPalette: new Set<(p?: { source?: string }) => void>(),
    zapperSelected: new Set<
      (p: {
        tabId: string;
        origin: string;
        selector: string;
        stopped?: boolean;
        config?: SiteBoostConfig;
      }) => void
    >(),
  };
  let syncStatus: SyncStatus = {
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
  };
  const emitSyncStatus = () => listeners.syncStatus.forEach((cb) => cb({ ...syncStatus }));
  const activeAiStreams = new Map<
    string,
    {
      timer: ReturnType<typeof setTimeout> | null;
      fullText: string;
      provider: string;
      model: string;
      cancelled: boolean;
    }
  >();
  const zoomByOrigin = new Map<string, number>();

  const emitTabs = () =>
    listeners.tabs.forEach((cb) => cb({ tabs: [...tabs], activeTabId, activeWorkspaceId }));
  const emitGroups = () => listeners.groups.forEach((cb) => cb([...tabGroups]));
  const emitFolders = () => listeners.folders.forEach((cb) => cb([...tabFolders]));
  const emitWorkspaces = () =>
    listeners.workspaces.forEach((cb) => cb({ workspaces: [...workspaces], activeWorkspaceId }));
  const emitSplit = () => listeners.split.forEach((cb) => cb({ ...splitView }));
  const emitGlance = () => listeners.glance.forEach((cb) => cb({ ...glanceState }));
  const emitMods = () => listeners.mods.forEach((cb) => cb([...modsList]));
  const emitPwaApps = () => listeners.pwaApps.forEach((cb) => cb([...installedPwas]));
  const getPilotStatusSnapshot = (): PilotStatus => ({
    posture: pilotPosture,
    dormant: pilotPosture === 'pure',
    activeSubprocessCount: 0,
    activeExpeditions: 0,
    pendingCheckpoint,
  });
  const emitPilotStatus = () => {
    const snap = getPilotStatusSnapshot();
    listeners.pilotStatus.forEach((cb) => cb(snap));
  };
  const emitSettings = () => listeners.settings.forEach((cb) => cb({ ...settings }));
  const emitTunnelStatus = () =>
    listeners.tunnelStatus.forEach((cb) => cb({ ...tunnelStatus }));
  const emitVaultStatus = () => {
    const status: VaultStatus = {
      initialized: vaultInitialized,
      unlocked: vaultUnlocked,
      entryCount: vaultEntries.length,
      usesSafeStorage: false,
      autoLockMinutes: vaultAutoLockMinutes,
      helloAvailable: true,
      helloEnabled: vaultInitialized && vaultHelloEnabled,
    };
    listeners.vaultStatus.forEach((cb) => cb(status));
  };
  const summarizeCards = (): VaultCardSummary[] =>
    vaultCards.map(({ cardNumber: _n, cvc: _c, ...summary }) => summary);
  const emitVaultCards = () => {
    const summaries = summarizeCards();
    listeners.vaultCards.forEach((cb) => cb(summaries));
  };
  const emitVaultAddresses = () => {
    const list = vaultAddresses.map((a) => ({ ...a }));
    listeners.vaultAddresses.forEach((cb) => cb(list));
  };
  const emitExtensions = () => {
    const manifest: ExtensionsManifest = { extensions: extensionsList.map((e) => ({ ...e })) };
    listeners.extensions.forEach((cb) => cb(manifest));
  };
  const emitProfiles = () => {
    const manifest: ProfilesManifest = {
      activeProfileId: profilesManifest.activeProfileId,
      profiles: profilesManifest.profiles.map((p) => ({ ...p })),
    };
    listeners.profiles.forEach((cb) => cb(manifest));
  };
  const emitSidebar = () => {
    listeners.sidebar.forEach((cb) => cb({ ...sidebarAppState }));
  };

  const applyTunnelModeState = (mode: TunnelMode) => {
    const valid = normalizeTunnelMode(mode);
    tunnelConfig = { ...tunnelConfig, mode: valid };
    settings = { ...settings, tunnel: { ...tunnelConfig } };
    if (valid === 'off') {
      tunnelStatus = {
        ...tunnelStatus,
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
      tunnelStatus = {
        ...tunnelStatus,
        mode: 'doh',
        state: 'connected',
        proxyPort: 49152,
        torBootstrapPercent: 0,
        torStatusText: 'Encrypted DNS (DoH) active',
        lastError: null,
        dohEnabled: true,
        dohQueriesTotal: (tunnelStatus.dohQueriesTotal ?? 0) + 1,
        dohLastLatencyMs: 18,
        dpiActive: false,
        quicDirect: false,
      };
    } else if (valid === 'fast-dpi') {
      tunnelStatus = {
        ...tunnelStatus,
        mode: 'fast-dpi',
        state: 'connected',
        proxyPort: 49152,
        torBootstrapPercent: 0,
        torStatusText: 'Fast DPI active',
        lastError: null,
        dohEnabled: true,
        dohQueriesTotal: (tunnelStatus.dohQueriesTotal ?? 0) + 1,
        dohLastLatencyMs: 22,
        dpiActive: Boolean(tunnelConfig.dpiSplitSni),
        quicDirect: false,
      };
    } else if (valid === 'proxy') {
      const display = formatRedactedProxyDisplay(tunnelConfig.customProxyUrl ?? '');
      tunnelStatus = {
        ...tunnelStatus,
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
      tunnelStatus = {
        ...tunnelStatus,
        mode: 'tor',
        state: 'connected',
        proxyPort: 49152,
        torBootstrapPercent: 100,
        torStatusText: 'Tor circuit ready (preview)',
        lastError: null,
        torCircuitGeneration: Math.max(1, tunnelStatus.torCircuitGeneration ?? 0),
        torEngine: 'arti-embedded',
        dpiActive: false,
        quicDirect: false,
      };
    }
    tunnelStatus = {
      ...tunnelStatus,
      onionSupported: true,
      firstPartyIsolation: true,
      torBridges: [...(tunnelConfig.torBridges ?? [])],
      torEphemeralPrivate: Boolean(tunnelConfig.torEphemeralPrivate),
    };
    emitTunnelStatus();
  };

  const getMetrics = (): SystemMetrics => ({
    timestamp: Date.now(),
    totalCpuPercent: 0.2,
    totalMemoryMB: 48,
    gpuMemoryMB: 8,
    gpuCpuPercent: 0.1,
    gpuVramMB: 8,
    gpuUsagePct: 0.4,
    gpuAdapterName: 'Preview Virtual GPU',
    activeTabCount: tabs.filter((t) => !t.isHibernated).length,
    hibernatedTabCount: tabs.filter((t) => t.isHibernated).length,
    estimatedMemorySavedMB: tabs.filter((t) => t.isHibernated).length * 95,
    estimatedCpuSavedPercent: tabs.filter((t) => t.isHibernated).length * 1.4,
    ecoMode: settings.eco.mode,
    processes: [
      { pid: 1001, type: 'Browser', name: 'Aether Native Host (Rust)', cpuPercent: 0.1, memoryKB: 18000 },
      { pid: 1002, type: 'GPU', name: 'WebView2 Compositor', cpuPercent: 0.1, memoryKB: 8400 },
      ...tabs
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
  });

  const buildPreviewScreenshot = (
    mode: ScreenshotMode = 'visible',
    clip?: ScreenshotClip
  ): ScreenshotResult => {
    const width =
      mode === 'region' && clip
        ? Math.max(1, Math.round(clip.width))
        : windowState.width;
    const height =
      mode === 'region' && clip
        ? Math.max(1, Math.round(clip.height))
        : mode === 'full'
          ? windowState.height * 2
          : windowState.height;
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
  };

  const noopUnsub = () => () => {};

  return {
    app: {
      async getSnapshot(): Promise<BrowserSnapshot> {
        return {
          tabs: [...tabs],
          activeTabId,
          tabGroups: [...tabGroups],
          workspaces: [...workspaces],
          activeWorkspaceId,
          splitView: { ...splitView },
          settings: { ...settings },
          windowState: { ...windowState },
          shieldStats: { ...shieldStats },
          bootstrap: {
            bookmarks: [...bookmarks],
            downloads: [...downloads],
            boosts: { ...boostsMap },
            updater: {
              status: 'idle',
              currentVersion: APP_VERSION,
              downloadedBytes: 0,
              totalBytes: 0,
              percent: 0,
              sha256Verified: false,
            },
            tunnel: { ...tunnelStatus },
            extensions: { extensions: extensionsList.map((e) => ({ ...e })) },
            profiles: {
              activeProfileId: profilesManifest.activeProfileId,
              profiles: profilesManifest.profiles.map((p) => ({ ...p })),
            },
            sidebar: { ...sidebarAppState },
            vaultStatus: {
              initialized: vaultInitialized,
              unlocked: vaultUnlocked,
              entryCount: vaultEntries.length,
              usesSafeStorage: false,
              autoLockMinutes: vaultAutoLockMinutes,
              helloAvailable: true,
              helloEnabled: vaultInitialized && vaultHelloEnabled,
            },
          },
          tabFolders: [...tabFolders],
          glance: { ...glanceState },
          lockedWorkspaceIds: workspaces
            .filter((w) => w.lockedByBiometric)
            .map((w) => w.id),
        };
      },
      async getInstallStatus(): Promise<AppInstallStatus> {
        return {
          installed: false,
          installPath: '%LOCALAPPDATA%\\Programs\\Aether Browser\\aether-browser.exe',
          isRunningInstalled: false,
          hasStartMenuShortcut: false,
          hasDesktopShortcut: false,
          isRegisteredBrowser: false,
        };
      },
      async installToWindows(desktopShortcut = true): Promise<AppInstallStatus> {
        return {
          installed: true,
          installPath: '%LOCALAPPDATA%\\Programs\\Aether Browser\\aether-browser.exe',
          isRunningInstalled: true,
          hasStartMenuShortcut: true,
          hasDesktopShortcut: desktopShortcut,
          isRegisteredBrowser: true,
        };
      },
      async openDefaultApps(): Promise<boolean> {
        return true;
      },
    },
    window: {
      async chromeReady() {
        return true;
      },
      async newWindow() {
        return { ok: true };
      },
      startDrag(_tabId?: string) {},
      async minimize() {},
      async toggleMaximize() {
        windowState = { ...windowState, isMaximized: !windowState.isMaximized };
        listeners.window.forEach((cb) => cb({ ...windowState }));
        return windowState;
      },
      async close() {},
      async toggleFullScreen() {
        windowState = { ...windowState, isFullScreen: !windowState.isFullScreen };
        listeners.window.forEach((cb) => cb({ ...windowState }));
        return windowState;
      },
      async setInsets() {},
      async setOverlayVisible() {},
      async setOverlayCutouts(_rects, _interactive, _preserveChromeFocus) {},
    },
    tabs: {
      async create(options?: CreateTabOptions) {
        const wsId = options?.workspaceId ?? activeWorkspaceId;
        const ws = workspaces.find((w) => w.id === wsId);
        const rawUrl = options?.url ?? INTERNAL_NEW_TAB_URL;
        const targetUrl =
          rawUrl.startsWith('aether://') ? rawUrl : resolveNavigationTarget(rawUrl, settings);
        const title = previewTitleForUrl(targetUrl);
        const isPrivate = options?.isPrivate ?? ws?.isPrivate ?? false;
        const tab: Tab = {
          id: nextId('tab'),
          url: targetUrl,
          title,
          favicon: '',
          isLoading: false,
          canGoBack: false,
          canGoForward: false,
          isPinned: options?.isPinned ?? false,
          isMuted: false,
          isAudible: false,
          isHibernated: false,
          groupId: options?.groupId ?? null,
          workspaceId: wsId,
          memoryKB: 24000,
          cpuPercent: 0.1,
          lastActiveAt: Date.now(),
          isPrivate,
          zoomFactor: 1,
          blockedCount: 0,
          parentTabId: options?.parentTabId ?? null,
        };
        tabs = [...tabs, tab];
        if (options?.activate !== false) activeTabId = tab.id;
        recordPreviewHistory(targetUrl, title, wsId, isPrivate);
        emitTabs();
        return tab;
      },
      async close(tabId: string) {
        const idx = tabs.findIndex((t) => t.id === tabId);
        const target = idx !== -1 ? tabs[idx] : undefined;
        if (target && !target.isPrivate) {
          closedTabs = [
            {
              url: target.url,
              title: target.title,
              favicon: target.favicon,
              workspaceId: target.workspaceId,
              groupId: target.groupId,
              isPinned: target.isPinned,
              closedAt: Date.now(),
            },
            ...closedTabs,
          ].slice(0, 30);
        }
        tabs = tabs.filter((t) => t.id !== tabId);
        if (activeTabId === tabId) {
          const wsId = target?.workspaceId ?? activeWorkspaceId;
          const sameWs = tabs.filter((t) => t.workspaceId === wsId);
          if (sameWs.length > 0) {
            const sameWsIdx = Math.min(idx, sameWs.length - 1);
            activeTabId = sameWs[Math.max(0, sameWsIdx)]?.id ?? sameWs[0]?.id ?? null;
          } else {
            activeTabId = tabs.find((t) => t.workspaceId === activeWorkspaceId)?.id ?? null;
          }
        }
        emitTabs();
      },
      async closeToRight(tabId: string) {
        const idx = tabs.findIndex((t) => t.id === tabId);
        const anchorTab = idx !== -1 ? tabs[idx] : undefined;
        if (!anchorTab) return 0;
        const targetWorkspaceId = anchorTab.workspaceId;
        const toCloseIds = new Set<string>();
        const newlyClosed: ClosedTabEntry[] = [];

        for (let i = idx + 1; i < tabs.length; i++) {
          const candidate = tabs[i];
          if (candidate && candidate.workspaceId === targetWorkspaceId && !candidate.isPinned) {
            toCloseIds.add(candidate.id);
            if (!candidate.isPrivate) {
              newlyClosed.push({
                url: candidate.url,
                title: candidate.title,
                favicon: candidate.favicon,
                workspaceId: candidate.workspaceId,
                groupId: candidate.groupId,
                isPinned: candidate.isPinned,
                closedAt: Date.now(),
              });
            }
          }
        }

        if (toCloseIds.size === 0) return 0;
        if (newlyClosed.length > 0) {
          closedTabs = [...newlyClosed.reverse(), ...closedTabs].slice(0, 30);
        }
        tabs = tabs.filter((t) => !toCloseIds.has(t.id));
        if (activeTabId && toCloseIds.has(activeTabId)) {
          activeTabId = tabId;
        }
        emitTabs();
        return toCloseIds.size;
      },
      async closeMany(tabIds: string[]) {
        const idSet = new Set(tabIds);
        const closed = tabs.filter((t) => idSet.has(t.id) && !t.isPinned);
        if (closed.length === 0) return 0;
        const newlyClosed: ClosedTabEntry[] = closed
          .filter((t) => !t.isPrivate)
          .map((t) => ({
            url: t.url,
            title: t.title,
            favicon: t.favicon,
            workspaceId: t.workspaceId,
            groupId: t.groupId,
            isPinned: t.isPinned,
            closedAt: Date.now(),
          }));
        if (newlyClosed.length > 0) {
          closedTabs = [...newlyClosed.reverse(), ...closedTabs].slice(0, 30);
        }
        const closedSet = new Set(closed.map((t) => t.id));
        tabs = tabs.filter((t) => !closedSet.has(t.id));
        if (activeTabId && closedSet.has(activeTabId)) {
          activeTabId = tabs.find((t) => t.workspaceId === activeWorkspaceId)?.id ?? tabs[0]?.id ?? null;
        }
        emitTabs();
        return closed.length;
      },
      async activate(tabId: string) {
        let targetWs: string | null = null;
        tabs = tabs.map((t) => {
          if (t.id === tabId) {
            targetWs = t.workspaceId;
            return { ...t, isHibernated: false, lastActiveAt: Date.now() };
          }
          return t;
        });
        activeTabId = tabId;
        if (targetWs && targetWs !== activeWorkspaceId) {
          activeWorkspaceId = targetWs;
          emitWorkspaces();
        }
        emitTabs();
      },
      async reopenClosed() {
        const entry = closedTabs.shift();
        if (!entry) return null;
        const tab: Tab = {
          id: nextId('tab'),
          url: entry.url,
          title: entry.title,
          favicon: entry.favicon,
          isLoading: false,
          canGoBack: false,
          canGoForward: false,
          isPinned: entry.isPinned,
          isMuted: false,
          isAudible: false,
          isHibernated: false,
          groupId: entry.groupId,
          workspaceId: entry.workspaceId,
          memoryKB: 24000,
          cpuPercent: 0.1,
          lastActiveAt: Date.now(),
          isPrivate: false,
          zoomFactor: 1,
          blockedCount: 0,
        };
        tabs = [...tabs, tab];
        activeTabId = tab.id;
        emitTabs();
        return tab;
      },
      async getClosed() {
        return [...closedTabs];
      },
      async duplicate(tabId: string) {
        const src = tabs.find((t) => t.id === tabId);
        if (!src) return null;
        const copy: Tab = { ...src, id: nextId('tab'), lastActiveAt: Date.now() };
        tabs = [...tabs, copy];
        activeTabId = copy.id;
        emitTabs();
        return copy;
      },
      async togglePin(tabId: string) {
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, isPinned: !t.isPinned } : t));
        emitTabs();
        return tabs.find((t) => t.id === tabId) ?? null;
      },
      async toggleMute(tabId: string) {
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, isMuted: !t.isMuted } : t));
        emitTabs();
        return tabs.find((t) => t.id === tabId) ?? null;
      },
      async reorder(tabId: string, toIndexOrId: number | string, placeAfter = false) {
        const fromIdx = tabs.findIndex((t) => t.id === tabId);
        const fromTab = fromIdx !== -1 ? tabs[fromIdx] : undefined;
        if (!fromTab) return;
        const fromPinned = fromTab.isPinned;
        if (typeof toIndexOrId === 'string') {
          if (toIndexOrId === tabId) return;
          const rawToIdx = tabs.findIndex((t) => t.id === toIndexOrId);
          const targetTab = rawToIdx !== -1 ? tabs[rawToIdx] : undefined;
          if (!targetTab || targetTab.isPinned !== fromPinned) return;
          const next = [...tabs];
          const [item] = next.splice(fromIdx, 1);
          if (!item) return;
          const adjToIdx = fromIdx < rawToIdx ? rawToIdx - 1 : rawToIdx;
          const insertAt = placeAfter ? adjToIdx + 1 : adjToIdx;
          next.splice(Math.min(insertAt, next.length), 0, item);
          tabs = next;
          emitTabs();
          return;
        }
        if (toIndexOrId < 0 || toIndexOrId >= tabs.length) return;
        const next = [...tabs];
        const [item] = next.splice(fromIdx, 1);
        if (!item) return;
        next.splice(toIndexOrId, 0, item);
        tabs = next;
        emitTabs();
      },
      async detachToWindow(tabId: string) {
        if (tabs.length <= 1) return { ok: false };
        const idx = tabs.findIndex((t) => t.id === tabId);
        const removed = idx !== -1 ? tabs[idx] : undefined;
        if (!removed) return { ok: false };
        tabs = tabs.filter((t) => t.id !== tabId);
        if (activeTabId === tabId) {
          const sameWs = tabs.filter((t) => t.workspaceId === removed.workspaceId);
          activeTabId = sameWs[Math.min(idx, Math.max(0, sameWs.length - 1))]?.id ?? tabs[0]?.id ?? null;
        }
        emitTabs();
        return { ok: true };
      },
      async dragHover(_active: boolean) {},
      async navigate(tabId: string, input: string) {
        const url = resolveNavigationTarget(input, settings);
        const title = previewTitleForUrl(url);
        const targetTab = tabs.find((t) => t.id === tabId);
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, url, title } : t));
        if (targetTab) {
          recordPreviewHistory(url, title, targetTab.workspaceId, targetTab.isPrivate);
        }
        emitTabs();
      },
      async goBack() {},
      async goForward() {},
      async getNavHistory(_tabId: string, _dir: 'back' | 'forward') {
        return history.slice(0, 10);
      },
      async reload() {},
      async stop() {},
      async setZoom(tabId: string, factor: number) {
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, zoomFactor: factor } : t));
        emitTabs();
        return factor;
      },
      async setScrollY(tabId: string, scrollY: number) {
        const exists = tabs.some((t) => t.id === tabId);
        if (!exists) return false;
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, scrollY } : t));
        return true;
      },
      async hibernate(tabId: string) {
        tabs = tabs.map((t) =>
          t.id === tabId ? { ...t, isHibernated: true, memoryKB: 2, cpuPercent: 0 } : t
        );
        emitTabs();
        return true;
      },
      async wake(tabId: string) {
        tabs = tabs.map((t) =>
          t.id === tabId ? { ...t, isHibernated: false, memoryKB: 24000 } : t
        );
        emitTabs();
        return true;
      },
      async hibernateInactive() {
        let count = 0;
        tabs = tabs.map((t) => {
          if (t.id !== activeTabId && !t.isPinned && !t.isHibernated) {
            count++;
            return { ...t, isHibernated: true, memoryKB: 2, cpuPercent: 0 };
          }
          return t;
        });
        emitTabs();
        return count;
      },
      async findInPage() {},
      async stopFind() {},
      async toggleDevTools() {},
      async captureScreenshot(tabId: string, mode: ScreenshotMode = 'visible', clip?: ScreenshotClip) {
        if (!tabs.some((t) => t.id === tabId)) return null;
        return buildPreviewScreenshot(mode, clip);
      },
      async print() {},
      async printToPdf() {
        return { ok: false, path: null };
      },
      async getReaderContent(tabId: string) {
        const t = tabs.find((x) => x.id === tabId);
        return {
          tabId,
          url: t?.url ?? '',
          title: t?.title ?? 'Reader Mode Preview',
          byline: 'Aether Reader Engine',
          siteName: 'Aether Browser',
          contentHtml:
            '<p>Reader Mode extracts clean, distraction-free typography from web articles.</p>',
          textContent:
            'Reader Mode extracts clean, distraction-free typography from web articles.',
          wordCount: 11,
          readingTimeMinutes: 1,
        };
      },
      async setGroup(tabId: string, groupId: string | null) {
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, groupId } : t));
        emitTabs();
      },
      async moveToWorkspace(tabId: string, workspaceId: string) {
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, workspaceId } : t));
        emitTabs();
      },
      async togglePip() {
        return { ok: false };
      },
      async translate(_tabId: string, _targetLang: string) {},
      async translateInPlace() {
        return { ok: false, count: 0 };
      },
      async translateRestore() {
        return { ok: true };
      },
      async translateText(text: string, _targetLang: string) {
        return { ok: true, translatedText: text };
      },
      async contextAction(_tabId: string, action: string, payload?: string) {
        if (action === 'copy-text' && payload && typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
          try {
            await navigator.clipboard.writeText(payload);
            return { ok: true };
          } catch {
            return { ok: false };
          }
        }
        return { ok: false };
      },
      async copyCleanUrl(_tabId: string, fallbackUrl = '') {
        const clean = stripTrackingParamsLocal(fallbackUrl);
        if (!clean) return '';
        if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
          await navigator.clipboard.writeText(clean);
        }
        return clean;
      },
      async viewSource(tabId: string) {
        const t = tabs.find((x) => x.id === tabId);
        if (!t || !/^https?:\/\//i.test(t.url)) return;
        await this.create({ url: `view-source:${t.url}`, workspaceId: t.workspaceId, activate: true });
      },
      async archiveToday(olderThanHours = settings.todayAutoArchiveHours ?? 24) {
        const cutoffMs = Date.now() - Math.max(1, olderThanHours) * 3_600_000;
        const toArchive = tabs.filter(
          (t) =>
            !t.isPinned &&
            (!t.pinTier || t.pinTier === 'none') &&
            t.id !== activeTabId &&
            (t.lastTouchedAt ?? t.lastActiveAt) <= cutoffMs
        );
        if (toArchive.length === 0) return 0;
        const archiveIds = new Set(toArchive.map((t) => t.id));
        closedTabs = [
          ...toArchive
            .filter((t) => !t.isPrivate)
            .map((t) => ({
              url: t.url,
              title: t.title,
              favicon: t.favicon,
              workspaceId: t.workspaceId,
              groupId: t.groupId,
              isPinned: t.isPinned,
              closedAt: Date.now(),
            })),
          ...closedTabs,
        ].slice(0, 50);
        tabs = tabs.filter((t) => !archiveIds.has(t.id));
        emitTabs();
        return toArchive.length;
      },
      async setPinTier(tabId: string, pinTier: TabPinTier, essentialContainerId?: string) {
        tabs = tabs.map((t) =>
          t.id === tabId
            ? {
                ...t,
                pinTier,
                isPinned: pinTier !== 'none',
                ...(essentialContainerId !== undefined ? { essentialContainerId } : {}),
              }
            : t
        );
        emitTabs();
        return tabs.find((t) => t.id === tabId) ?? null;
      },
      async setFolder(tabId: string, folderId: string | null) {
        const normalized = folderId && folderId.trim() ? folderId.trim() : null;
        tabs = tabs.map((t) => (t.id === tabId ? { ...t, folderId: normalized } : t));
        emitTabs();
        return tabs.find((t) => t.id === tabId) ?? null;
      },
    },
    folders: {
      async upsert(folder: TabFolder) {
        const exists = tabFolders.some((f) => f.id === folder.id);
        tabFolders = exists
          ? tabFolders.map((f) => (f.id === folder.id ? { ...folder } : f))
          : [...tabFolders, { ...folder }];
        emitFolders();
        return [...tabFolders];
      },
      async delete(folderId: string) {
        tabFolders = tabFolders.filter((f) => f.id !== folderId && f.parentFolderId !== folderId);
        tabs = tabs.map((t) => (t.folderId === folderId ? { ...t, folderId: null } : t));
        emitFolders();
        emitTabs();
        return [...tabFolders];
      },
    },
    zoom: {
      async get(origin: string) {
        return zoomByOrigin.get(origin) ?? 1.0;
      },
      async set(origin: string, factor: number) {
        const clamped = Math.max(0.25, Math.min(3.0, Number(factor) || 1.0));
        zoomByOrigin.set(origin, clamped);
        return clamped;
      },
    },
    screenshot: {
      async capture(mode: ScreenshotMode, clip?: ScreenshotClip) {
        return buildPreviewScreenshot(mode, clip);
      },
    },
    groups: {
      async create(name: string, color: TabGroupColor, workspaceId?: string) {
        const g: TabGroup = {
          id: nextId('grp'),
          name,
          color,
          collapsed: false,
          workspaceId: workspaceId ?? activeWorkspaceId,
        };
        tabGroups = [...tabGroups, g];
        emitGroups();
        return g;
      },
      async update(groupId: string, patch) {
        tabGroups = tabGroups.map((g) => (g.id === groupId ? { ...g, ...patch } : g));
        emitGroups();
        return tabGroups.find((g) => g.id === groupId) ?? null;
      },
      async delete(groupId: string) {
        tabGroups = tabGroups.filter((g) => g.id !== groupId);
        tabs = tabs.map((t) => (t.groupId === groupId ? { ...t, groupId: null } : t));
        emitGroups();
        emitTabs();
      },
    },
    workspaces: {
      async create(
        name: string,
        icon: string,
        color: TabGroupColor,
        isPrivate = false,
        strictIsolation = false,
        themeOverride?: ThemeMode | '',
        accentOverride?: string
      ) {
        const id = nextId('ws');
        const ws: Workspace = {
          id,
          name,
          icon,
          color,
          partition: isPrivate ? `private:${id}` : `persist:${id}`,
          isPrivate,
          strictIsolation: isPrivate ? false : strictIsolation,
          ...(themeOverride ? { themeOverride } : {}),
          ...(accentOverride ? { accentOverride } : {}),
        };
        workspaces = [...workspaces, ws];
        emitWorkspaces();
        return ws;
      },
      async switch(workspaceId: string, targetTabId?: string) {
        if (!workspaces.some((w) => w.id === workspaceId)) return;
        activeWorkspaceId = workspaceId;
        const wsTabs = tabs.filter((t) => t.workspaceId === workspaceId);
        let targetTab = targetTabId ? wsTabs.find((t) => t.id === targetTabId) : undefined;
        if (!targetTab) {
          targetTab =
            wsTabs.length > 0
              ? wsTabs.reduce((best, cur) => (cur.lastActiveAt >= best.lastActiveAt ? cur : best))
              : undefined;
        }
        if (!targetTab) {
          const ws = workspaces.find((w) => w.id === workspaceId);
          targetTab = {
            id: nextId('tab'),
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
            workspaceId,
            memoryKB: 24000,
            cpuPercent: 0.1,
            lastActiveAt: Date.now(),
            isPrivate: ws?.isPrivate ?? false,
            zoomFactor: 1,
          };
          tabs = [...tabs, targetTab];
        }
        activeTabId = targetTab.id;
        emitTabs();
        emitWorkspaces();
      },
      async update(workspaceId: string, patch) {
        workspaces = workspaces.map((w) => {
          if (w.id !== workspaceId) return w;
          const next: Workspace = { ...w, ...patch };
          if (patch.themeOverride === '') delete next.themeOverride;
          if (patch.accentOverride === '') delete next.accentOverride;
          return next;
        });
        emitWorkspaces();
        return workspaces.find((w) => w.id === workspaceId) ?? null;
      },
      async delete(workspaceId: string) {
        if (workspaces.length <= 1) return;
        workspaces = workspaces.filter((w) => w.id !== workspaceId);
        tabs = tabs.filter((t) => t.workspaceId !== workspaceId);
        if (activeWorkspaceId === workspaceId) {
          activeWorkspaceId = workspaces[0]?.id ?? 'ws-default';
          activeTabId = tabs.find((t) => t.workspaceId === activeWorkspaceId)?.id ?? null;
        }
        emitWorkspaces();
        emitTabs();
      },
      async setRoutingRules(workspaceId: string, rules: SpaceRoutingRule[]) {
        workspaces = workspaces.map((w) =>
          w.id === workspaceId ? { ...w, routingRules: [...rules] } : w
        );
        emitWorkspaces();
        return workspaces.find((w) => w.id === workspaceId) ?? null;
      },
      async testRoute(
        url: string,
        currentWorkspaceId = activeWorkspaceId,
        openerTabId?: string | null
      ): Promise<SpaceRouteTestResult> {
        const allRules = workspaces.flatMap((w) => w.routingRules ?? []).filter((r) => r.enabled);
        let matched: SpaceRoutingRule | undefined;
        try {
          const parsed = new URL(url.trim());
          const host = parsed.hostname.toLowerCase();
          matched = allRules.find((r) => {
            const pat = r.pattern.trim().toLowerCase();
            if (!pat) return false;
            if (r.matchType === 'domain') {
              return pat.startsWith('*.')
                ? host.endsWith(pat.slice(1))
                : host === pat || host.endsWith(`.${pat}`);
            }
            if (r.matchType === 'glob') {
              const regexSrc = pat.replace(/[.+^${}()|[\]\\]/g, '\\$&').replace(/\*/g, '.*');
              return new RegExp(`^${regexSrc}$`, 'i').test(url);
            }
            try {
              return new RegExp(r.pattern, 'i').test(url);
            } catch {
              return false;
            }
          });
        } catch {
          return { action: 'no-match' };
        }
        if (openerTabId && isDefaultOAuthBypassUrl(url)) {
          return {
            action: 'bypassed-oauth',
            ruleId: matched?.id,
            targetWorkspaceId: matched?.targetWorkspaceId,
            reason: 'oauth-sso-guard',
          };
        }
        if (!matched) return { action: 'no-match' };
        if (matched.targetWorkspaceId === currentWorkspaceId) {
          return {
            action: 'already-in-target',
            ruleId: matched.id,
            targetWorkspaceId: matched.targetWorkspaceId,
          };
        }
        return {
          action: 'route',
          ruleId: matched.id,
          targetWorkspaceId: matched.targetWorkspaceId,
          behavior: matched.behavior,
          matchType: matched.matchType,
        };
      },
      async lock(workspaceId: string) {
        workspaces = workspaces.map((w) =>
          w.id === workspaceId ? { ...w, lockedByBiometric: true } : w
        );
        emitWorkspaces();
        return { ok: true, locked: true };
      },
      async unlock(workspaceId: string) {
        workspaces = workspaces.map((w) =>
          w.id === workspaceId ? { ...w, lockedByBiometric: false } : w
        );
        emitWorkspaces();
        return { ok: true, locked: false };
      },
    },
    splitView: {
      async enable(leftTabId?: string, rightTabId?: string) {
        const left = leftTabId ?? activeTabId;
        const right = rightTabId ?? tabs.find((t) => t.id !== left)?.id ?? left;
        splitView = {
          ...splitView,
          enabled: true,
          leftTabId: left,
          rightTabId: right,
          activePane: 'left',
          ratio: 0.5,
          layout: splitView.layout ?? 'cols-2',
          panes: [
            { tabId: left, workspaceId: tabs.find((t) => t.id === left)?.workspaceId ?? null },
            { tabId: right, workspaceId: tabs.find((t) => t.id === right)?.workspaceId ?? null },
          ],
          activePaneIndex: 0,
        };
        emitSplit();
        return splitView;
      },
      async disable() {
        splitView = {
          enabled: false,
          leftTabId: null,
          rightTabId: null,
          activePane: 'left',
          ratio: 0.5,
          layout: 'cols-2',
          panes: [],
          activePaneIndex: 0,
          secondaryRatio: 0.5,
          crossRatio: 0.5,
        };
        emitSplit();
        return splitView;
      },
      async setRatio(ratio: number) {
        splitView = { ...splitView, ratio: Math.max(0.2, Math.min(0.8, ratio)) };
        emitSplit();
        return splitView;
      },
      async swap() {
        splitView = {
          ...splitView,
          leftTabId: splitView.rightTabId,
          rightTabId: splitView.leftTabId,
        };
        emitSplit();
        return splitView;
      },
      async setActivePane(pane: 'left' | 'right') {
        splitView = {
          ...splitView,
          activePane: pane,
          activePaneIndex: pane === 'right' ? 1 : 0,
        };
        emitSplit();
        return splitView;
      },
      async setLayout(layout: SplitLayoutPreset) {
        splitView = { ...splitView, enabled: true, layout };
        emitSplit();
        return splitView;
      },
      async setPanes(panes: SplitPaneSlot[]) {
        splitView = {
          ...splitView,
          enabled: panes.length >= 2,
          panes: [...panes],
          leftTabId: panes[0]?.tabId ?? splitView.leftTabId,
          rightTabId: panes[1]?.tabId ?? splitView.rightTabId,
        };
        emitSplit();
        return splitView;
      },
      async setRatios(ratios: { ratio?: number; secondaryRatio?: number; crossRatio?: number }) {
        splitView = {
          ...splitView,
          ...(ratios.ratio !== undefined ? { ratio: clamp(ratios.ratio, 0.2, 0.8) } : {}),
          ...(ratios.secondaryRatio !== undefined
            ? { secondaryRatio: clamp(ratios.secondaryRatio, 0.2, 0.8) }
            : {}),
          ...(ratios.crossRatio !== undefined
            ? { crossRatio: clamp(ratios.crossRatio, 0.2, 0.8) }
            : {}),
        };
        emitSplit();
        return splitView;
      },
    },
    glance: {
      async open(url: string, sourceTabId?: string | null) {
        glanceState = {
          open: true,
          url: resolveNavigationTarget(url, settings),
          title: previewTitleForUrl(url),
          sourceTabId: sourceTabId ?? activeTabId,
          workspaceId: activeWorkspaceId,
          loading: false,
        };
        emitGlance();
        return { ...glanceState };
      },
      async close() {
        glanceState = {
          open: false,
          url: null,
          title: null,
          sourceTabId: null,
          workspaceId: null,
          loading: false,
        };
        emitGlance();
        return { ...glanceState };
      },
      async promoteToTab() {
        if (!glanceState.open || !glanceState.url) return null;
        const targetUrl = glanceState.url;
        const wsId = glanceState.workspaceId ?? activeWorkspaceId;
        const ws = workspaces.find((w) => w.id === wsId);
        const created: Tab = {
          id: nextId('tab'),
          url: targetUrl,
          title: glanceState.title ?? previewTitleForUrl(targetUrl),
          favicon: '',
          isLoading: false,
          canGoBack: false,
          canGoForward: false,
          isPinned: false,
          isMuted: false,
          isAudible: false,
          isHibernated: false,
          groupId: null,
          workspaceId: wsId,
          memoryKB: 24000,
          cpuPercent: 0.1,
          lastActiveAt: Date.now(),
          isPrivate: ws?.isPrivate ?? false,
          zoomFactor: 1,
        };
        tabs = [...tabs, created];
        activeTabId = created.id;
        glanceState = { open: false, url: null, title: null, sourceTabId: null, loading: false };
        emitGlance();
        emitTabs();
        return created;
      },
      async promoteToSplit() {
        const sourceId = glanceState.sourceTabId ?? activeTabId;
        const promoted = await this.promoteToTab();
        if (promoted) {
          splitView = {
            ...splitView,
            enabled: true,
            leftTabId: sourceId ?? promoted.id,
            rightTabId: promoted.id,
            activePane: 'right',
            ratio: 0.5,
            layout: 'cols-2',
          };
          emitSplit();
        }
        return { ...splitView };
      },
    },
    omnibox: {
      async suggest(): Promise<OmniboxSuggestion[]> {
        return [];
      },
    },
    bookmarks: {
      async list() {
        return [...bookmarks];
      },
      async add(b) {
        if (hasUnsafeUrlScheme(b.url)) {
          throw new Error('Unsafe bookmark URL scheme');
        }
        const entry: Bookmark = { ...b, id: nextId('bm'), createdAt: Date.now() };
        bookmarks = [entry, ...bookmarks];
        return entry;
      },
      async remove(id: string) {
        bookmarks = bookmarks.filter((b) => b.id !== id);
        return true;
      },
      async update(id: string, patch) {
        if (patch.url !== undefined && hasUnsafeUrlScheme(patch.url)) {
          throw new Error('Unsafe bookmark URL scheme');
        }
        bookmarks = bookmarks.map((b) => (b.id === id ? { ...b, ...patch } : b));
        return bookmarks.find((b) => b.id === id) ?? null;
      },
      async reorder(orderedIds: string[]) {
        const byId = new Map(bookmarks.map((b) => [b.id, b]));
        const next: Bookmark[] = [];
        for (const id of orderedIds) {
          const item = byId.get(id);
          if (item) {
            next.push(item);
            byId.delete(id);
          }
        }
        for (const rest of byId.values()) next.push(rest);
        bookmarks = next;
        return [...bookmarks];
      },
      async renameFolder(oldName: string, newName: string) {
        const trimmed = newName.trim();
        if (!trimmed) return [...bookmarks];
        bookmarks = bookmarks.map((b) => (b.folder === oldName ? { ...b, folder: trimmed } : b));
        return [...bookmarks];
      },
      async deleteFolder(name: string) {
        bookmarks = bookmarks.filter((b) => b.folder !== name);
        return [...bookmarks];
      },
      async isBookmarked(url: string) {
        return bookmarks.some((b) => b.url === url);
      },
      async exportHtml() {
        const escapeHtml = (s: string) =>
          s
            .replace(/&/g, '&amp;')
            .replace(/</g, '&lt;')
            .replace(/>/g, '&gt;')
            .replace(/"/g, '&quot;')
            .replace(/'/g, '&#39;');
        return `<!DOCTYPE NETSCAPE-Bookmark-file-1><DL><p>${bookmarks
          .filter((b) => isSafeNavigationUrl(b.url))
          .map((b) => `<DT><A HREF="${escapeHtml(b.url)}">${escapeHtml(b.title)}</A>`)
          .join('\n')}</DL><p>`;
      },
      async importHtml() {
        return 0;
      },
    },
    history: {
      async query(search?: string, limit = 200, workspaceId?: string | null) {
        const activeWs = workspaces.find((w) => w.id === activeWorkspaceId);
        if (activeWs?.isPrivate) return [];
        const isolatedIds = new Set(
          workspaces.filter((w) => w.strictIsolation || w.isPrivate).map((w) => w.id)
        );
        const targetWs = activeWs?.strictIsolation
          ? activeWorkspaceId
          : workspaceId && workspaceId !== 'all'
            ? isolatedIds.has(workspaceId) && workspaceId !== activeWorkspaceId
              ? null
              : workspaceId
            : null;
        const q = search?.trim().toLowerCase() ?? '';
        return history
          .filter((h) => {
            const effWs = h.workspaceId ?? 'ws-default';
            if (targetWs) {
              if (effWs !== targetWs) return false;
            } else if (isolatedIds.has(effWs)) {
              return false;
            }
            if (!q) return true;
            return h.title.toLowerCase().includes(q) || h.url.toLowerCase().includes(q);
          })
          .slice(0, limit);
      },
      async delete(id: string) {
        history = history.filter((h) => h.id !== id);
        return true;
      },
      async deleteDomain(domain: string, workspaceId?: string | null) {
        const target = normalizeForgetfulDomain(domain);
        if (!target) return 0;
        const isolatedIds = new Set(
          workspaces.filter((w) => w.strictIsolation || w.isPrivate).map((w) => w.id)
        );
        const targetWs = workspaceId && workspaceId !== 'all' ? workspaceId : null;
        const before = history.length;
        history = history.filter((h) => {
          if (normalizeForgetfulDomain(h.url) !== target) return true;
          const effWs = h.workspaceId ?? 'ws-default';
          if (targetWs) {
            return effWs !== targetWs;
          }
          return isolatedIds.has(effWs);
        });
        return before - history.length;
      },
      async deleteBatch(ids: string[]) {
        const idSet = new Set(ids);
        if (idSet.size === 0) return 0;
        const before = history.length;
        history = history.filter((h) => !idSet.has(h.id));
        return before - history.length;
      },
      async clear(range?: 'hour' | 'day' | 'week' | 'all', workspaceId?: string | null) {
        const ms = rangeToMs(range);
        const cutoff = ms !== null ? Date.now() - ms : null;
        history = history.filter((h) => {
          const matchesWs =
            !workspaceId || workspaceId === 'all' || (h.workspaceId ?? 'ws-default') === workspaceId;
          const matchesRange = cutoff === null || h.lastVisitedAt >= cutoff;
          return !(matchesWs && matchesRange);
        });
      },
    },
    downloads: {
      async list() {
        return [...downloads];
      },
      async pause() {
        return true;
      },
      async resume() {
        return true;
      },
      async cancel() {
        return true;
      },
      async delete(id: string) {
        const before = downloads.length;
        downloads = downloads.filter((d) => d.id !== id);
        const removed = downloads.length < before;
        if (removed) {
          listeners.downloads.forEach((cb) => cb([...downloads]));
        }
        return removed;
      },
      async open() {
        return true;
      },
      async showInFolder() {
        return true;
      },
      async clearCompleted() {
        const next = downloads.filter((d) => d.state === 'progressing' || d.state === 'paused');
        if (next.length !== downloads.length) {
          downloads = next;
          listeners.downloads.forEach((cb) => cb([...downloads]));
        }
      },
    },
    shell: {
      async showFileInFolder(_filePath: string) {
        return true;
      },
    },
    dialog: {
      async pickFolder(_initialDir?: string): Promise<FolderPickResult> {
        return { canceled: true };
      },
    },
    settings: {
      async get() {
        return { ...settings };
      },
      async update(patch: Partial<BrowserSettings>) {
        settings = {
          ...settings,
          ...patch,
          ntpWidgets: patch.ntpWidgets
            ? { ...settings.ntpWidgets, ...patch.ntpWidgets }
            : settings.ntpWidgets,
          resourceLimiter: patch.resourceLimiter
            ? { ...settings.resourceLimiter, ...patch.resourceLimiter }
            : settings.resourceLimiter,
          eco: patch.eco ? { ...settings.eco, ...patch.eco } : settings.eco,
          shield: patch.shield ? { ...settings.shield, ...patch.shield } : settings.shield,
          tunnel: patch.tunnel
            ? sanitizeTunnelConfig({ ...tunnelConfig, ...patch.tunnel })
            : settings.tunnel,
        };
        if (patch.shield) {
          shieldConfig = settings.shield;
          if (patch.shield.dohProvider) {
            tunnelStatus = { ...tunnelStatus, dohProvider: patch.shield.dohProvider };
            emitTunnelStatus();
          }
        }
        if (patch.tunnel && settings.tunnel) {
          tunnelConfig = settings.tunnel;
          if (patch.tunnel.mode !== undefined) {
            applyTunnelModeState(tunnelConfig.mode);
          }
        }
        emitSettings();
        return { ...settings };
      },
    },
    performance: {
      async getMetrics() {
        return getMetrics();
      },
      async setEcoMode(mode: EcoMode) {
        const policy: EcoPolicy = { ...ECO_MODE_PRESETS[mode] };
        settings = { ...settings, eco: policy };
        emitSettings();
        return policy;
      },
      async updateEcoPolicy(patch: Partial<EcoPolicy>) {
        settings = { ...settings, eco: { ...settings.eco, ...patch } };
        emitSettings();
        return settings.eco;
      },
      async updateLimiter(patch: Partial<ResourceLimiterConfig>) {
        const merged: ResourceLimiterConfig = { ...settings.resourceLimiter, ...patch };
        settings = {
          ...settings,
          resourceLimiter: {
            ...merged,
            cpuLimitPercent: Math.round(clamp(merged.cpuLimitPercent, 10, 100)),
            ramLimitMb: Math.round(clamp(merged.ramLimitMb, 256, 16384)),
            networkDownloadKbps: Math.max(0, Math.round(merged.networkDownloadKbps)),
            networkUploadKbps: Math.max(0, Math.round(merged.networkUploadKbps)),
          },
        };
        emitSettings();
        return settings.resourceLimiter;
      },
      async trimMemory() {
        return { ok: true, freedMB: 42 };
      },
      async killTab(tabId: string) {
        const idx = tabs.findIndex((t) => t.id === tabId);
        const target = idx !== -1 ? tabs[idx] : undefined;
        if (!target) return false;
        tabs = tabs.filter((t) => t.id !== tabId);
        if (activeTabId === tabId) {
          const sameWs = tabs.filter((t) => t.workspaceId === target.workspaceId);
          if (sameWs.length > 0) {
            const sameWsIdx = Math.min(idx, sameWs.length - 1);
            activeTabId = sameWs[Math.max(0, sameWsIdx)]?.id ?? sameWs[0]?.id ?? null;
          } else {
            activeTabId = tabs.find((t) => t.workspaceId === activeWorkspaceId)?.id ?? null;
          }
        }
        emitTabs();
        return true;
      },
      async setTelemetryActive(active: boolean) {
        telemetryActive = Boolean(active);
        void telemetryActive;
        return true;
      },
    },
    security: {
      async getShieldConfig() {
        return { ...shieldConfig };
      },
      async updateShieldConfig(patch: Partial<ShieldConfig>) {
        const nextProvider = patch.dohProvider ?? shieldConfig.dohProvider;
        const nextCustomUrl = (patch.dohCustomUrl ?? shieldConfig.dohCustomUrl ?? '').trim();
        if (nextProvider === 'custom' && nextCustomUrl && !/^https:\/\/.+/i.test(nextCustomUrl)) {
          throw new Error('Custom DoH URL must start with https://');
        }
        shieldConfig = { ...shieldConfig, ...patch };
        settings = { ...settings, shield: shieldConfig };
        if (
          patch.dohProvider !== undefined ||
          patch.dohCustomUrl !== undefined ||
          patch.dohEnabled !== undefined
        ) {
          tunnelStatus = {
            ...tunnelStatus,
            dohProvider: shieldConfig.dohProvider || 'cloudflare',
            dohCustomUrl: shieldConfig.dohCustomUrl || '',
            dohEnabled: Boolean(shieldConfig.dohEnabled),
          };
          emitTunnelStatus();
        }
        emitSettings();
        return { ...shieldConfig };
      },
      async setSiteOverride(host: string, override: Partial<SiteShieldOverride> | null) {
        const nextOverrides = { ...shieldConfig.siteOverrides };
        if (!override) {
          delete nextOverrides[host];
        } else {
          nextOverrides[host] = {
            host,
            enabled: override.enabled ?? true,
            blockAds: override.blockAds ?? shieldConfig.blockAds,
            blockTrackers: override.blockTrackers ?? shieldConfig.blockTrackers,
            blockScripts: override.blockScripts ?? false,
            antiFingerprint: override.antiFingerprint ?? shieldConfig.antiFingerprint,
            blockThirdPartyCookies:
              override.blockThirdPartyCookies ?? shieldConfig.blockThirdPartyCookies,
            httpsOnly: override.httpsOnly ?? shieldConfig.httpsOnly,
          };
        }
        shieldConfig = { ...shieldConfig, siteOverrides: nextOverrides };
        settings = { ...settings, shield: shieldConfig };
        emitSettings();
        return { ...shieldConfig };
      },
      async toggleWhitelist(origin: string) {
        const exists = shieldConfig.customWhitelist.includes(origin);
        shieldConfig = {
          ...shieldConfig,
          customWhitelist: exists
            ? shieldConfig.customWhitelist.filter((o) => o !== origin)
            : [...shieldConfig.customWhitelist, origin],
        };
        settings = { ...settings, shield: shieldConfig };
        emitSettings();
        return !exists;
      },
      async toggleForgetfulDomain(domain: string): Promise<ForgetfulDomainToggleResult> {
        const normalized = normalizeForgetfulDomain(domain);
        const current = shieldConfig.forgetfulDomains ?? [];
        if (!normalized) {
          return { domain: '', enabled: false, forgetfulDomains: [...current] };
        }
        const exists = current.includes(normalized);
        const next = exists
          ? current.filter((d) => d !== normalized)
          : [...current, normalized];
        shieldConfig = { ...shieldConfig, forgetfulDomains: next };
        settings = { ...settings, shield: shieldConfig };
        emitSettings();
        return { domain: normalized, enabled: !exists, forgetfulDomains: [...next] };
      },
      async getShieldStats() {
        return { ...shieldStats };
      },
      async resetShieldStats() {
        shieldStats = {
          ...shieldStats,
          totalBlocked: 0,
          adBlockCount: 0,
          trackerBlockCount: 0,
          cryptominerBlockCount: 0,
          malwareBlockCount: 0,
          popupsBlocked: 0,
          cookieBannersBlocked: 0,
        };
      },
      async getSiteInfo(url: string): Promise<SiteSecurityInfo> {
        const isInternal = url.startsWith('aether://');
        const isHttps = url.startsWith('https://');
        let origin = url;
        if (!isInternal) {
          try {
            const parsedOrigin = new URL(url).origin;
            if (parsedOrigin && parsedOrigin !== 'null') {
              origin = parsedOrigin;
            }
          } catch {
            // keep raw
          }
        }
        return {
          url,
          origin,
          state: isInternal ? 'internal' : isHttps ? 'secure' : 'insecure',
          isHttps,
          isWhitelisted: shieldConfig.customWhitelist.includes(origin),
          blockedOnPage: 0,
          permissions: permissions.filter((p) => p.origin === origin),
          mixedContent: false,
        };
      },
      async getPermissions(origin?: string) {
        return origin ? permissions.filter((p) => p.origin === origin) : [...permissions];
      },
      async setPermission(
        origin: string,
        permission: PermissionType,
        decision: PermissionDecision
      ) {
        permissions = [
          ...permissions.filter((p) => !(p.origin === origin && p.permission === permission)),
          { origin, permission, decision, updatedAt: Date.now() },
        ];
      },
      async respondPermissionPrompt(payload: PermissionPromptResponsePayload) {
        if (payload.remember) {
          permissions = [
            ...permissions.filter(
              (p) => !(p.origin === payload.origin && p.permission === payload.permission)
            ),
            {
              origin: payload.origin,
              permission: payload.permission,
              decision: payload.decision,
              updatedAt: Date.now(),
            },
          ];
        }
        return { ok: true };
      },
      async clearPermissions(origin?: string) {
        permissions = origin ? permissions.filter((p) => p.origin !== origin) : [];
      },
      async allowCertBypass(_originUrl: string) {
        return { ok: true };
      },
      async clearBrowsingData(options: ClearBrowsingDataOptions) {
        const ms = options.rangeMs !== undefined ? options.rangeMs : rangeToMs(options.range);
        const cutoff = ms !== null ? Date.now() - ms : null;
        if (options.history) {
          history = cutoff === null ? [] : history.filter((h) => h.lastVisitedAt < cutoff);
        }
        if (options.downloads) {
          downloads =
            cutoff === null ? [] : downloads.filter((d) => d.startedAt < cutoff);
        }
        if (options.closedTabs) closedTabs = [];
      },
      async clearSiteData(_origin: string) {
        // Preview fallback no-op
      },
      async panicBurn() {
        history = [];
        closedTabs = [];
        tabs = tabs.filter((t) => !t.isPrivate);
        emitTabs();
        return { ok: true };
      },
      async getAudit() {
        return {
          cspEnforced: true,
          sandboxEnabled: true,
          contextIsolation: true,
          nodeIntegrationDisabled: true,
          httpsOnly: shieldConfig.httpsOnly,
          antiFingerprint: shieldConfig.antiFingerprint,
          shieldEnabled: shieldConfig.enabled,
          vaultStatus: {
            initialized: vaultInitialized,
            unlocked: vaultUnlocked,
            entryCount: vaultEntries.length,
            usesSafeStorage: false,
            autoLockMinutes: vaultAutoLockMinutes,
            failedAttempts: 0,
            lockedUntil: null,
          },
        };
      },
      async getFilterLists(): Promise<FilterListsStatus> {
        return {
          totalRules: filterListsState.totalRules,
          lists: filterListsState.lists.map((l) => ({ ...l })),
        };
      },
      async updateFilterLists() {
        const now = Date.now();
        filterListsState = {
          totalRules: filterListsState.lists
            .filter((l) => l.enabled !== false)
            .reduce((sum, l) => sum + l.ruleCount, 0),
          lists: filterListsState.lists.map((l) => ({ ...l, updatedAt: now })),
        };
        return {
          ok: true,
          totalRules: filterListsState.totalRules,
          lists: filterListsState.lists.map((l) => ({ ...l })),
        };
      },
      async setFilterListEnabled(id: string, enabled: boolean) {
        const nextLists = filterListsState.lists.map((l) =>
          l.id === id ? { ...l, enabled } : l
        );
        const totalRules = nextLists
          .filter((l) => l.enabled !== false)
          .reduce((sum, l) => sum + l.ruleCount, 0);
        filterListsState = { totalRules, lists: nextLists };
        return { ok: true, totalRules, lists: nextLists.map((l) => ({ ...l })) };
      },
      async addCustomFilterUrl(url: string) {
        const clean = url.trim();
        let host = 'custom';
        try {
          host = new URL(clean).hostname || 'custom';
        } catch {
          return { ok: false };
        }
        const id = `custom-${host}`;
        if (!filterListsState.lists.some((l) => l.id === id)) {
          filterListsState.lists.push({
            id,
            name: `Custom: ${host}`,
            ruleCount: 0,
            updatedAt: Date.now(),
            enabled: true,
          });
        }
        shieldConfig = {
          ...shieldConfig,
          customFilterUrls: Array.from(new Set([...(shieldConfig.customFilterUrls ?? []), clean])),
        };
        return {
          ok: true,
          id,
          totalRules: filterListsState.totalRules,
          lists: filterListsState.lists.map((l) => ({ ...l })),
        };
      },
      async removeCustomFilterUrl(url: string) {
        const clean = url.trim();
        let host = 'custom';
        try {
          host = new URL(clean).hostname || 'custom';
        } catch {
          // ignore
        }
        const id = `custom-${host}`;
        const nextLists = filterListsState.lists.filter((l) => l.id !== id);
        const totalRules = nextLists
          .filter((l) => l.enabled !== false)
          .reduce((sum, l) => sum + l.ruleCount, 0);
        filterListsState = { totalRules, lists: nextLists };
        shieldConfig = {
          ...shieldConfig,
          customFilterUrls: (shieldConfig.customFilterUrls ?? []).filter((u) => u !== clean),
        };
        return {
          ok: true,
          totalRules: filterListsState.totalRules,
          lists: filterListsState.lists.map((l) => ({ ...l })),
        };
      },
    },
    vault: {
      async getStatus(): Promise<VaultStatus> {
        return {
          initialized: vaultInitialized,
          unlocked: vaultUnlocked,
          entryCount: vaultEntries.length,
          usesSafeStorage: false,
          autoLockMinutes: vaultAutoLockMinutes,
          helloAvailable: true,
          helloEnabled: vaultInitialized && vaultHelloEnabled,
        };
      },
      async setup(masterPassword: string) {
        vaultInitialized = true;
        vaultUnlocked = true;
        vaultMasterPassword = masterPassword;
        vaultHelloEnabled = false;
        vaultHelloClearOnLock = false;
        emitVaultStatus();
        return true;
      },
      async unlock(masterPassword: string) {
        if (!vaultInitialized || !vaultMasterPassword) {
          return false;
        }
        if (masterPassword !== vaultMasterPassword) {
          return false;
        }
        vaultUnlocked = true;
        emitVaultStatus();
        return true;
      },
      async lock() {
        vaultUnlocked = false;
        if (vaultHelloClearOnLock) {
          vaultHelloEnabled = false;
        }
        emitVaultStatus();
      },
      async setAutoLock(minutes: number): Promise<VaultStatus> {
        const clamped = Number.isFinite(minutes) ? Math.max(0, Math.min(1440, Math.round(minutes))) : 15;
        vaultAutoLockMinutes = clamped;
        settings = { ...settings, vaultAutoLockMinutes: clamped };
        emitSettings();
        emitVaultStatus();
        return {
          initialized: vaultInitialized,
          unlocked: vaultUnlocked,
          entryCount: vaultEntries.length,
          usesSafeStorage: false,
          autoLockMinutes: vaultAutoLockMinutes,
          helloAvailable: true,
          helloEnabled: vaultInitialized && vaultHelloEnabled,
        };
      },
      async changeMasterPassword(currentPassword: string, newPassword: string) {
        if (!vaultInitialized) {
          return { ok: false, error: 'Vault is not initialized' };
        }
        if (vaultMasterPassword && currentPassword !== vaultMasterPassword) {
          return { ok: false, error: 'Current master password is incorrect' };
        }
        if (!newPassword || newPassword.length < 10) {
          return { ok: false, error: 'New master password must be at least 10 characters' };
        }
        vaultMasterPassword = newPassword;
        vaultUnlocked = true;
        vaultHelloEnabled = false;
        emitVaultStatus();
        return { ok: true };
      },
      async helloStatus(): Promise<VaultHelloStatus> {
        return {
          available: true,
          enabled: vaultInitialized && vaultHelloEnabled,
          biometricType: 'windows-hello',
          clearOnLock: vaultHelloClearOnLock,
          ...(vaultInitialized ? {} : { unavailableReason: 'vault-uninitialized' as const }),
        };
      },
      async helloEnable(masterPassword?: string, clearOnLock?: boolean): Promise<VaultHelloStatus> {
        if (!vaultInitialized) {
          throw new Error('Vault is not initialized');
        }
        if (!vaultUnlocked) {
          if (!masterPassword || masterPassword !== vaultMasterPassword) {
            throw new Error('Invalid master password');
          }
          vaultUnlocked = true;
        }
        vaultHelloEnabled = true;
        vaultHelloClearOnLock = Boolean(clearOnLock);
        emitVaultStatus();
        return {
          available: true,
          enabled: true,
          biometricType: 'windows-hello',
          clearOnLock: vaultHelloClearOnLock,
        };
      },
      async helloDisable(): Promise<VaultHelloStatus> {
        vaultHelloEnabled = false;
        emitVaultStatus();
        return {
          available: true,
          enabled: false,
          biometricType: 'windows-hello',
          clearOnLock: vaultHelloClearOnLock,
        };
      },
      async unlockHello(): Promise<boolean> {
        if (!vaultInitialized || !vaultHelloEnabled) {
          return false;
        }
        vaultUnlocked = true;
        emitVaultStatus();
        return true;
      },
      async list(origin?: string): Promise<VaultEntrySummary[]> {
        if (!vaultUnlocked) return [];
        const rawOrigin = origin?.trim() ?? '';
        let filtered = vaultEntries;
        if (rawOrigin) {
          const targetHost = normalizeForgetfulDomain(rawOrigin);
          filtered = vaultEntries.filter((e) => {
            if (e.origin === rawOrigin) return true;
            if (!targetHost) return false;
            const entryHost = normalizeForgetfulDomain(e.origin);
            return (
              entryHost === targetHost ||
              entryHost.endsWith(`.${targetHost}`) ||
              targetHost.endsWith(`.${entryHost}`)
            );
          });
        }
        return filtered.map(({ password: _p, totpSecret, ...rest }) => ({
          ...rest,
          hasTotp: Boolean(totpSecret),
        }));
      },
      async get(id: string) {
        if (!vaultUnlocked) return null;
        return vaultEntries.find((e) => e.id === id) ?? null;
      },
      async save(entry) {
        if (!vaultUnlocked) {
          throw new Error('Vault is locked');
        }
        const now = Date.now();
        if (entry.id) {
          const existing = vaultEntries.find((e) => e.id === entry.id);
          if (!existing) {
            throw new Error('Vault entry not found');
          }
          const updated: VaultEntry = {
            ...existing,
            ...entry,
            id: existing.id,
            createdAt: existing.createdAt,
            updatedAt: now,
            passwordUpdatedAt:
              entry.password !== existing.password
                ? now
                : (existing.passwordUpdatedAt ?? existing.updatedAt),
          };
          vaultEntries = vaultEntries.map((e) => (e.id === entry.id ? updated : e));
          const { password: _p, totpSecret, ...summary } = updated;
          return { ...summary, hasTotp: Boolean(totpSecret) };
        }
        const created: VaultEntry = {
          ...entry,
          id: nextId('v'),
          createdAt: now,
          updatedAt: now,
          passwordUpdatedAt: now,
        };
        vaultEntries = [created, ...vaultEntries];
        const { password: _p, totpSecret, ...summary } = created;
        return { ...summary, hasTotp: Boolean(totpSecret) };
      },
      async delete(id: string) {
        if (!vaultUnlocked) return false;
        vaultEntries = vaultEntries.filter((e) => e.id !== id);
        return true;
      },
      async generatePassword(length = 20, options?: PasswordGenOptions) {
        const lower = options?.lowercase === false ? '' : 'abcdefghijkmnopqrstuvwxyz';
        const upper = options?.uppercase === false ? '' : 'ABCDEFGHJKLMNPQRSTUVWXYZ';
        const nums = options?.numbers === false ? '' : '23456789';
        const syms = options?.symbols === false ? '' : '!@#$%^&*()-_=+[]{}';
        const pool = lower + upper + nums + syms || 'abcdefghijkmnopqrstuvwxyz';
        let out = '';
        const arr = new Uint32Array(length);
        crypto.getRandomValues(arr);
        for (let i = 0; i < length; i++) {
          out += pool[(arr[i] ?? 0) % pool.length] ?? 'a';
        }
        return out;
      },
      async getTotp(id: string): Promise<TotpCode | null> {
        const found = vaultEntries.find((e) => e.id === id);
        if (!found?.totpSecret) return null;
        const period = 30;
        const remainingSecs = period - (Math.floor(Date.now() / 1000) % period);
        return { code: '000000', remainingSecs, period };
      },
      async commitPrompt(): Promise<VaultCommitPromptResult> {
        return { ok: true, action: 'saved' };
      },
      async dismissPrompt() {},
      async fillTab() {
        return { ok: true };
      },
      async getAutofillState(tabId?: string): Promise<VaultAutofillStatePayload> {
        const t = tabs.find((x) => x.id === (tabId ?? activeTabId));
        return {
          tabId: t?.id ?? null,
          origin: null,
          hasForm: false,
          locked: !vaultUnlocked,
          initialized: vaultInitialized,
          hasAnyEntries: vaultEntries.length > 0,
          entries: [],
        };
      },
      async getHealth(): Promise<VaultHealthReport> {
        if (!vaultUnlocked) {
          return {
            score: 100,
            totalEntries: 0,
            weakCount: 0,
            shortCount: 0,
            reusedCount: 0,
            oldCount: 0,
            missingTotpCount: 0,
            weakIds: [],
            shortIds: [],
            reusedIds: [],
            oldIds: [],
            totpEnabledCount: 0,
            issues: [],
          };
        }
        const totpCount = vaultEntries.filter((e) => Boolean(e.totpSecret)).length;
        const pwdCounts = new Map<string, number>();
        for (const e of vaultEntries) {
          if (e.password) {
            pwdCounts.set(e.password, (pwdCounts.get(e.password) ?? 0) + 1);
          }
        }
        const now = Date.now();
        const oldCutoffMs = 180 * 24 * 60 * 60 * 1000;
        const weakIds: string[] = [];
        const shortIds: string[] = [];
        const reusedIds: string[] = [];
        const oldIds: string[] = [];
        const issues: VaultHealthIssue[] = [];

        for (const e of vaultEntries) {
          const pwd = e.password ?? '';
          const classes =
            (/[a-z]/.test(pwd) ? 1 : 0) +
            (/[A-Z]/.test(pwd) ? 1 : 0) +
            (/[0-9]/.test(pwd) ? 1 : 0) +
            (/[^a-zA-Z0-9]/.test(pwd) ? 1 : 0);
          const isShort = pwd.length < 12;
          if (isShort) shortIds.push(e.id);
          const isWeak =
            pwd.length < 10 ||
            classes < 3 ||
            /^(password|123456|qwerty|admin|letmein)/i.test(pwd);
          if (isWeak) {
            weakIds.push(e.id);
            issues.push({
              entryId: e.id,
              title: e.title,
              origin: e.origin,
              username: e.username,
              issue: 'weak',
            });
          }
          if ((pwdCounts.get(pwd) ?? 0) > 1) {
            reusedIds.push(e.id);
            issues.push({
              entryId: e.id,
              title: e.title,
              origin: e.origin,
              username: e.username,
              issue: 'reused',
            });
          }
          const pwdTs = e.passwordUpdatedAt ?? e.updatedAt;
          if (now - pwdTs > oldCutoffMs) {
            oldIds.push(e.id);
            issues.push({
              entryId: e.id,
              title: e.title,
              origin: e.origin,
              username: e.username,
              issue: 'old',
            });
          }
        }

        const total = vaultEntries.length;
        const shortCount = shortIds.length;
        const penalty =
          weakIds.length * 18 + shortCount * 8 + reusedIds.length * 14 + oldIds.length * 6;
        const score = total === 0 ? 100 : Math.max(0, Math.min(100, 100 - penalty));

        return {
          score,
          totalEntries: total,
          weakCount: weakIds.length,
          shortCount,
          reusedCount: reusedIds.length,
          oldCount: oldIds.length,
          missingTotpCount: Math.max(0, total - totpCount),
          weakIds,
          shortIds,
          reusedIds,
          oldIds,
          totpEnabledCount: totpCount,
          issues,
        };
      },
      async checkBreaches(): Promise<VaultBreachReport> {
        if (!vaultUnlocked) {
          return {
            checkedCount: 0,
            breachedEntries: [],
            checkedAt: Date.now(),
            error: 'Vault is locked',
          };
        }
        const commonExposed = new Map<string, number>([
          ['password', 9_800_000],
          ['123456', 24_000_000],
          ['12345678', 8_200_000],
          ['qwerty', 4_100_000],
          ['password123', 1_250_000],
          ['admin123', 640_000],
          ['letmein', 920_000],
        ]);
        const breachedEntries: VaultBreachEntry[] = [];
        for (const entry of vaultEntries) {
          const hit = commonExposed.get(entry.password.toLowerCase());
          if (hit) {
            breachedEntries.push({ id: entry.id, title: entry.title, count: hit });
          }
        }
        return {
          checkedCount: vaultEntries.length,
          breachedEntries,
          checkedAt: Date.now(),
        };
      },
      async getCards(): Promise<VaultCardSummary[]> {
        if (!vaultUnlocked) return [];
        return summarizeCards();
      },
      async getCard(id: string): Promise<VaultCard | null> {
        if (!vaultUnlocked) return null;
        return vaultCards.find((c) => c.id === id) ?? null;
      },
      async saveCard(card: VaultCardInput): Promise<VaultCardSummary> {
        if (!vaultUnlocked) {
          throw new Error('Password vault is locked');
        }
        const now = Date.now();
        const digits = (card.cardNumber ?? '').replace(/\D/g, '');
        const last4 = card.last4?.trim() || (digits.length >= 4 ? digits.slice(-4) : digits);
        const brand = card.brand?.trim() || detectCardBrand(card.cardNumber ?? '');
        const existing = card.id ? vaultCards.find((c) => c.id === card.id) : undefined;
        const saved: VaultCard = {
          id: existing?.id ?? nextId('card'),
          label: card.label ?? '',
          cardholderName: card.cardholderName ?? '',
          brand,
          last4,
          cardNumber: card.cardNumber ?? existing?.cardNumber ?? '',
          expMonth: Number(card.expMonth) || 1,
          expYear: Number(card.expYear) || 2028,
          cvc: card.cvc ?? existing?.cvc ?? '',
          createdAt: existing?.createdAt ?? now,
          updatedAt: now,
        };
        vaultCards = existing
          ? vaultCards.map((c) => (c.id === existing.id ? saved : c))
          : [saved, ...vaultCards];
        emitVaultCards();
        const { cardNumber: _n, cvc: _c, ...summary } = saved;
        return summary;
      },
      async deleteCard(id: string): Promise<boolean> {
        if (!vaultUnlocked) {
          throw new Error('Password vault is locked');
        }
        const before = vaultCards.length;
        vaultCards = vaultCards.filter((c) => c.id !== id);
        const deleted = vaultCards.length < before;
        emitVaultCards();
        return deleted;
      },
      async getAddresses(): Promise<VaultAddress[]> {
        if (!vaultUnlocked) return [];
        return vaultAddresses.map((a) => ({ ...a }));
      },
      async saveAddress(address: VaultAddressInput): Promise<VaultAddress> {
        if (!vaultUnlocked) {
          throw new Error('Password vault is locked');
        }
        const now = Date.now();
        const existing = address.id ? vaultAddresses.find((a) => a.id === address.id) : undefined;
        const saved: VaultAddress = {
          id: existing?.id ?? nextId('addr'),
          label: address.label ?? '',
          fullName: address.fullName ?? '',
          email: address.email ?? '',
          phone: address.phone ?? '',
          line1: address.line1 ?? '',
          line2: address.line2 ?? '',
          city: address.city ?? '',
          state: address.state ?? '',
          postalCode: address.postalCode ?? '',
          country: address.country ?? '',
          createdAt: existing?.createdAt ?? now,
          updatedAt: now,
        };
        vaultAddresses = existing
          ? vaultAddresses.map((a) => (a.id === existing.id ? saved : a))
          : [saved, ...vaultAddresses];
        emitVaultAddresses();
        return { ...saved };
      },
      async deleteAddress(id: string): Promise<boolean> {
        if (!vaultUnlocked) {
          throw new Error('Password vault is locked');
        }
        const before = vaultAddresses.length;
        vaultAddresses = vaultAddresses.filter((a) => a.id !== id);
        const deleted = vaultAddresses.length < before;
        emitVaultAddresses();
        return deleted;
      },
      async autofillInline(payload: {
        tabId?: string;
        kind: InlineAutofillKind;
        itemId?: string;
      }): Promise<InlineAutofillResult> {
        if (!vaultUnlocked) {
          return { ok: false, reason: 'vault-locked' };
        }
        const targetTab = tabs.find((t) => t.id === (payload.tabId || activeTabId));
        if (!targetTab) {
          return { ok: false, reason: 'tab-not-found' };
        }
        if (targetTab.isPrivate || (tunnelStatus.mode === 'tor' && tunnelConfig.torEphemeralPrivate)) {
          return { ok: false, reason: 'disallowed-context' };
        }
        return { ok: true, kind: payload.kind };
      },
      async passkeysList(_rpId?: string): Promise<VaultPasskeySummary[]> {
        return [];
      },
      async sshList(_workspaceId?: string): Promise<VaultSshKeySummary[]> {
        return [];
      },
    },
    extensions: {
      async list(): Promise<ExtensionsManifest> {
        return { extensions: extensionsList.map((e) => ({ ...e })) };
      },
      async installUnpacked(path?: string): Promise<ExtensionInstallResult> {
        if (!path?.trim()) {
          return { canceled: true };
        }
        const cleanPath = path.trim();
        const folderName = cleanPath.split(/[\\/]/).filter(Boolean).pop() || 'Unpacked Extension';
        const ext: InstalledExtension = {
          id: `ext-${folderName.toLowerCase().replace(/[^a-z0-9-_]+/g, '-')}`,
          name: folderName,
          version: '1.0.0',
          description: 'Preview unpacked extension',
          enabled: true,
          manifestVersion: 3,
          permissions: ['storage'],
          installPath: cleanPath,
          installedAt: Date.now(),
        };
        extensionsList = [...extensionsList.filter((e) => e.id !== ext.id), ext];
        const manifest = { extensions: extensionsList.map((e) => ({ ...e })) };
        emitExtensions();
        return { canceled: false, extension: ext, manifest };
      },
      async installArchive(path?: string): Promise<ExtensionInstallResult> {
        if (!path?.trim()) {
          return { canceled: true };
        }
        const cleanPath = path.trim();
        const fileName = (cleanPath.split(/[\\/]/).filter(Boolean).pop() || 'extension.zip').replace(
          /\.(zip|crx)$/i,
          ''
        );
        const ext: InstalledExtension = {
          id: `ext-${fileName.toLowerCase().replace(/[^a-z0-9-_]+/g, '-')}`,
          name: fileName,
          version: '1.0.0',
          description: 'Preview packaged extension',
          enabled: true,
          manifestVersion: 3,
          permissions: ['tabs', 'storage'],
          installPath: cleanPath,
          installedAt: Date.now(),
        };
        extensionsList = [...extensionsList.filter((e) => e.id !== ext.id), ext];
        const manifest = { extensions: extensionsList.map((e) => ({ ...e })) };
        emitExtensions();
        return { canceled: false, extension: ext, manifest };
      },
      async toggle(id: string, enabled: boolean): Promise<ExtensionsManifest> {
        if (!extensionsList.some((e) => e.id === id)) {
          throw new Error(`Extension not found: ${id}`);
        }
        extensionsList = extensionsList.map((e) => (e.id === id ? { ...e, enabled } : e));
        emitExtensions();
        return { extensions: extensionsList.map((e) => ({ ...e })) };
      },
      async remove(id: string): Promise<ExtensionsManifest> {
        if (!extensionsList.some((e) => e.id === id)) {
          throw new Error(`Extension not found: ${id}`);
        }
        extensionsList = extensionsList.filter((e) => e.id !== id);
        emitExtensions();
        return { extensions: extensionsList.map((e) => ({ ...e })) };
      },
      async pin(id: string, pinned: boolean): Promise<ExtensionsManifest> {
        extensionsList = extensionsList.map((e) =>
          e.id === id ? { ...e, pinnedToToolbar: pinned } : e
        );
        emitExtensions();
        return { extensions: extensionsList.map((e) => ({ ...e })) };
      },
    },
    profiles: {
      async list(): Promise<ProfilesManifest> {
        return {
          activeProfileId: profilesManifest.activeProfileId,
          profiles: profilesManifest.profiles.map((p) => ({ ...p })),
        };
      },
      async create(
        payload: string | { name: string; avatarColor?: string; avatarEmoji?: string }
      ): Promise<BrowserProfile> {
        const raw = typeof payload === 'string' ? { name: payload } : payload;
        const name = raw.name.trim();
        if (!name) {
          throw new Error('Profile name cannot be empty');
        }
        const now = Date.now();
        const slug = name
          .toLowerCase()
          .replace(/[^a-z0-9-_]+/g, '-')
          .replace(/^-+|-+$/g, '') || 'profile';
        let id = slug === 'default' ? 'profile' : slug;
        if (profilesManifest.profiles.some((p) => p.id === id)) {
          id = `${id}-${profilesManifest.profiles.length + 1}`;
        }
        const created: BrowserProfile = {
          id,
          name: name.slice(0, 64),
          avatarColor: raw.avatarColor || '#6366f1',
          avatarEmoji: raw.avatarEmoji || '🌐',
          createdAt: now,
          lastUsedAt: now,
        };
        profilesManifest = {
          ...profilesManifest,
          profiles: [...profilesManifest.profiles, created],
        };
        emitProfiles();
        return { ...created };
      },
      async update(patch: {
        id: string;
        name?: string;
        avatarColor?: string;
        avatarEmoji?: string;
      }): Promise<BrowserProfile> {
        const existing = profilesManifest.profiles.find((p) => p.id === patch.id);
        if (!existing) {
          throw new Error(`Profile not found: ${patch.id}`);
        }
        if (patch.name !== undefined && !patch.name.trim()) {
          throw new Error('Profile name cannot be empty');
        }
        const updated: BrowserProfile = {
          ...existing,
          ...(patch.name !== undefined ? { name: patch.name.trim().slice(0, 64) } : {}),
          ...(patch.avatarColor !== undefined ? { avatarColor: patch.avatarColor } : {}),
          ...(patch.avatarEmoji !== undefined ? { avatarEmoji: patch.avatarEmoji } : {}),
        };
        profilesManifest = {
          ...profilesManifest,
          profiles: profilesManifest.profiles.map((p) => (p.id === patch.id ? updated : p)),
        };
        emitProfiles();
        return { ...updated };
      },
      async delete(id: string): Promise<ProfilesManifest> {
        const cleanId = id.trim();
        if (!cleanId) throw new Error('Missing profile id');
        if (cleanId.toLowerCase() === 'default') {
          throw new Error('Cannot delete the default profile');
        }
        if (!profilesManifest.profiles.some((p) => p.id === cleanId)) {
          throw new Error(`Cannot remove profile: ${cleanId}`);
        }
        const remaining = profilesManifest.profiles.filter((p) => p.id !== cleanId);
        profilesManifest = {
          activeProfileId:
            profilesManifest.activeProfileId === cleanId
              ? (remaining[0]?.id ?? 'default')
              : profilesManifest.activeProfileId,
          profiles: remaining,
        };
        emitProfiles();
        return {
          activeProfileId: profilesManifest.activeProfileId,
          profiles: profilesManifest.profiles.map((p) => ({ ...p })),
        };
      },
      async switch(id: string): Promise<ProfileSwitchResult> {
        const target = profilesManifest.profiles.find((p) => p.id === id);
        if (!target) {
          throw new Error(`Profile not found: ${id}`);
        }
        const now = Date.now();
        profilesManifest = {
          activeProfileId: id,
          profiles: profilesManifest.profiles.map((p) =>
            p.id === id ? { ...p, lastUsedAt: now } : p
          ),
        };
        emitProfiles();
        return {
          ok: true,
          profileId: id,
          pid: 9999,
          manifest: {
            activeProfileId: profilesManifest.activeProfileId,
            profiles: profilesManifest.profiles.map((p) => ({ ...p })),
          },
        };
      },
    },
    sidebar: {
      async getState(): Promise<SidebarAppState> {
        return { ...sidebarAppState };
      },
      async openApp(payload: {
        appId: string;
        url: string;
        width?: number;
      }): Promise<SidebarAppState> {
        const appId = payload.appId?.trim();
        if (!appId) throw new Error('Invalid or missing sidebar appId');
        let parsed: URL;
        try {
          parsed = new URL(payload.url.trim());
        } catch {
          throw new Error('Invalid sidebar URL');
        }
        if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
          throw new Error('Sidebar apps only allow http:// or https:// URLs');
        }
        sidebarAppState = {
          open: true,
          appId,
          url: parsed.toString(),
          width:
            payload.width !== undefined
              ? Math.round(clamp(payload.width, 260, 640))
              : sidebarAppState.width,
        };
        emitSidebar();
        return { ...sidebarAppState };
      },
      async closeApp(): Promise<SidebarAppState> {
        sidebarAppState = { ...sidebarAppState, open: false };
        emitSidebar();
        return { ...sidebarAppState };
      },
      async resize(width: number): Promise<SidebarAppState> {
        sidebarAppState = {
          ...sidebarAppState,
          width: Math.round(clamp(width, 260, 640)),
        };
        emitSidebar();
        return { ...sidebarAppState };
      },
      async navigate(url: string): Promise<SidebarAppState> {
        let parsed: URL;
        try {
          parsed = new URL(url.trim());
        } catch {
          throw new Error('Invalid sidebar URL');
        }
        if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
          throw new Error('Sidebar apps only allow http:// or https:// URLs');
        }
        sidebarAppState = {
          ...sidebarAppState,
          url: parsed.toString(),
        };
        emitSidebar();
        return { ...sidebarAppState };
      },
    },
    boosts: {
      async list() {
        return { ...boostsMap };
      },
      async save(origin, config) {
        boostsMap = { ...boostsMap, [origin]: normalizeBoostConfig(origin, config) };
        writeStorageJson(BOOSTS_STORAGE_KEY, boostsMap);
      },
      async delete(origin) {
        const next = { ...boostsMap };
        delete next[origin];
        boostsMap = next;
        writeStorageJson(BOOSTS_STORAGE_KEY, boostsMap);
      },
      async apply() {},
      async startZapper() {
        return { ok: true, active: true };
      },
      async stopZapper() {
        return { ok: true, active: false };
      },
    },
    readingList: {
      async list() {
        return [...readingList];
      },
      async add(item) {
        if (hasUnsafeUrlScheme(item.url)) {
          throw new Error('Unsafe reading list URL scheme');
        }
        const created: ReadingListItem = {
          id: nextId('rl'),
          url: item.url,
          title: item.title || item.url,
          favicon: item.favicon,
          addedAt: Date.now(),
          isRead: false,
        };
        readingList = [created, ...readingList.filter((x) => x.url !== item.url)];
        writeStorageJson(READING_LIST_KEY, readingList);
        return created;
      },
      async toggleRead(id) {
        readingList = readingList.map((x) => (x.id === id ? { ...x, isRead: !x.isRead } : x));
        writeStorageJson(READING_LIST_KEY, readingList);
      },
      async delete(id) {
        readingList = readingList.filter((x) => x.id !== id);
        writeStorageJson(READING_LIST_KEY, readingList);
      },
    },
    notes: {
      async get() {
        return notesText;
      },
      async save(text) {
        notesText = text;
        try {
          if (typeof localStorage !== 'undefined') localStorage.setItem(NOTES_KEY, text);
        } catch {
          // ignore
        }
      },
    },
    sessions: {
      async list() {
        return [...sessions];
      },
      async save(name, fallbackTabs) {
        const savedTabs = fallbackTabs
          ? fallbackTabs.map((t, idx) => ({
              id: nextId(`saved-${idx}`),
              url: t.url,
              title: t.title,
              favicon: '',
              isPinned: false,
              isMuted: false,
              groupId: null,
              workspaceId: activeWorkspaceId,
              zoomFactor: 1,
            }))
          : tabs
              .filter((t) => !t.isPrivate)
              .map((t) => ({
                id: t.id,
                url: t.url,
                title: t.title,
                favicon: t.favicon,
                isPinned: t.isPinned,
                isMuted: t.isMuted,
                groupId: t.groupId,
                workspaceId: t.workspaceId,
                zoomFactor: t.zoomFactor,
                ...(t.scrollY !== undefined ? { scrollY: t.scrollY } : {}),
                ...(t.islandId !== undefined ? { islandId: t.islandId } : {}),
              }));
        const created: SessionSnapshot = {
          id: nextId('sess'),
          name,
          createdAt: Date.now(),
          tabs: savedTabs,
        };
        sessions = [created, ...sessions];
        writeStorageJson(SESSIONS_STORAGE_KEY, sessions);
        return created;
      },
      async restore(id) {
        const found = sessions.find((s) => s.id === id);
        if (!found) return;
        for (const t of found.tabs) {
          const safeUrl = isSafeNavigationUrl(t.url) ? t.url : INTERNAL_NEW_TAB_URL;
          tabs = [
            ...tabs,
            {
              id: nextId('tab'),
              url: safeUrl,
              title: t.title,
              favicon: t.favicon ?? '',
              isLoading: false,
              canGoBack: false,
              canGoForward: false,
              isPinned: Boolean(t.isPinned),
              isMuted: Boolean(t.isMuted),
              isAudible: false,
              isHibernated: false,
              groupId: t.groupId ?? null,
              workspaceId: t.workspaceId || activeWorkspaceId,
              memoryKB: 24000,
              cpuPercent: 0.1,
              lastActiveAt: Date.now(),
              isPrivate: false,
              zoomFactor: typeof t.zoomFactor === 'number' && t.zoomFactor > 0 ? t.zoomFactor : 1,
              ...(t.scrollY !== undefined ? { scrollY: t.scrollY } : {}),
              ...(t.islandId !== undefined ? { islandId: t.islandId } : {}),
              blockedCount: 0,
            },
          ];
        }
        emitTabs();
      },
      async delete(id) {
        sessions = sessions.filter((s) => s.id !== id);
        writeStorageJson(SESSIONS_STORAGE_KEY, sessions);
      },
      async restoreCrash() {
        return { ok: true, restoredCount: 0 };
      },
    },
    importer: {
      async detect() {
        return [];
      },
      async run(
        browserIdOrOptions: string | (ImportOptions & { browserId: string }),
        maybeOptions?: ImportOptions
      ): Promise<ImportResult> {
        const browserId =
          typeof browserIdOrOptions === 'string'
            ? browserIdOrOptions
            : browserIdOrOptions.browserId;
        const opts: ImportOptions =
          typeof browserIdOrOptions === 'string'
            ? (maybeOptions ?? {})
            : browserIdOrOptions;
        const wantBookmarks =
          opts.bookmarks ?? (!opts.history && !opts.passwords && !opts.passwordsCsv);
        let passwordsImported = 0;
        if (opts.passwordsCsv && opts.passwordsCsv.trim()) {
          const lines = opts.passwordsCsv
            .trim()
            .split(/\r?\n/)
            .filter((l) => l.trim().length > 0);
          const hasHeader = Boolean(lines[0] && /url|origin|username|password/i.test(lines[0]));
          const rows = hasHeader ? lines.slice(1) : lines;
          passwordsImported = rows.length;
          if (vaultUnlocked) {
            const now = Date.now();
            for (const row of rows) {
              const cols = row.split(',').map((c) => c.trim().replace(/^"|"$/g, ''));
              const [nameOrUrl = '', urlOrUser = '', userOrPass = '', maybePass = ''] = cols;
              const origin = urlOrUser.includes('://') ? urlOrUser : nameOrUrl;
              const username = urlOrUser.includes('://') ? userOrPass : urlOrUser;
              const password = urlOrUser.includes('://') ? maybePass : userOrPass;
              if (origin && password && !hasUnsafeUrlScheme(origin)) {
                vaultEntries = [
                  {
                    id: nextId('v'),
                    title: nameOrUrl || origin,
                    origin,
                    username,
                    password,
                    createdAt: now,
                    updatedAt: now,
                    passwordUpdatedAt: now,
                  },
                  ...vaultEntries,
                ];
              }
            }
          }
        } else if (opts.passwords) {
          passwordsImported = 2;
        }
        let historyImported = 0;
        if (opts.history) {
          historyImported = 3;
          const now = Date.now();
          const mockHistory: HistoryEntry[] = [
            {
              id: nextId('h'),
              url: 'https://news.ycombinator.com',
              title: 'Hacker News',
              visitCount: 4,
              lastVisitedAt: now - 3_600_000,
            },
            {
              id: nextId('h'),
              url: 'https://doc.rust-lang.org',
              title: 'Rust Documentation',
              visitCount: 7,
              lastVisitedAt: now - 7_200_000,
            },
            {
              id: nextId('h'),
              url: 'https://react.dev',
              title: 'React',
              visitCount: 3,
              lastVisitedAt: now - 10_800_000,
            },
          ];
          history = [...mockHistory, ...history];
        }
        const bookmarksImported = wantBookmarks && browserId ? 5 : 0;
        return {
          browserId,
          bookmarksImported,
          skippedDuplicates: 0,
          historyImported,
          passwordsImported,
        };
      },
    },
    media: (() => {
      const mediaApi: AetherAPI['media'] = {
        async list() {
          return tabs
            .filter((t) => t.isAudible || t.isMuted)
            .map((t) => ({
              tabId: t.id,
              title: t.title,
              url: t.url,
              favicon: t.favicon,
              isAudible: t.isAudible,
              isMuted: t.isMuted,
              isPaused: Boolean(t.mediaPaused),
              workspaceId: t.workspaceId,
            }));
        },
        async control(tabId, action) {
          const exists = tabs.some((t) => t.id === tabId);
          if (!exists) return { ok: false };
          if (action === 'mute' || action === 'unmute') {
            tabs = tabs.map((t) =>
              t.id === tabId ? { ...t, isMuted: action === 'mute' } : t
            );
            emitTabs();
          } else if (action === 'play') {
            tabs = tabs.map((t) =>
              t.id === tabId ? { ...t, mediaPaused: false, isAudible: true } : t
            );
            emitTabs();
          } else if (action === 'pause') {
            tabs = tabs.map((t) =>
              t.id === tabId ? { ...t, mediaPaused: true, isAudible: false } : t
            );
            emitTabs();
          } else if (action === 'toggle') {
            tabs = tabs.map((t) => {
              if (t.id !== tabId) return t;
              const nextPaused = !t.mediaPaused;
              return { ...t, mediaPaused: nextPaused, isAudible: !nextPaused };
            });
            emitTabs();
          }
          return { ok: true };
        },
        async redockPip(tabId) {
          await mediaApi.control(tabId, 'pip');
          const target = tabs.find((t) => t.id === tabId);
          if (target) {
            if (target.workspaceId && target.workspaceId !== activeWorkspaceId) {
              activeWorkspaceId = target.workspaceId;
              emitWorkspaces();
            }
            activeTabId = target.id;
            emitTabs();
          }
          return {
            ok: Boolean(target),
            tabId,
            workspaceId: target?.workspaceId,
          };
        },
      };
      return mediaApi;
    })(),
    ai: {
      async chat(messages, options, draftConfig) {
        const last = messages[messages.length - 1]?.content ?? '';
        const resolvedDraft = draftConfig ?? options?.draftConfig;
        return {
          ok: true,
          message: `Preview AI response for: ${last.slice(0, 80)}`,
          provider: resolvedDraft?.provider || settings.aiProvider,
          model: resolvedDraft?.model || settings.aiModel,
        };
      },
      async chatStream(messages, options, draftConfig) {
        const requestId = options?.requestId?.trim() || nextId('ai');
        const resolvedDraft = draftConfig ?? options?.draftConfig;
        const provider = resolvedDraft?.provider || settings.aiProvider;
        const model = resolvedDraft?.model || settings.aiModel;
        if (!options?.summarizeLang && messages.length === 0) {
          return {
            ok: false,
            requestId,
            streaming: false,
            provider,
            model,
            error: 'No messages provided',
          };
        }
        const targetTab = options?.tabId ? tabs.find((x) => x.id === options.tabId) : undefined;
        const last = messages[messages.length - 1]?.content ?? '';
        const fullResponse = options?.summarizeLang
          ? `Preview summary for "${targetTab?.title ?? options.tabId ?? 'Current Page'}": concise highlights streamed token by token.`
          : `Preview AI response for: ${last.slice(0, 80)}`;
        const tokens = fullResponse.match(/\S+\s*/g) ?? [fullResponse];
        const streamState = {
          timer: null as ReturnType<typeof setTimeout> | null,
          fullText: '',
          provider,
          model,
          cancelled: false,
        };
        activeAiStreams.set(requestId, streamState);

        let index = 0;
        const pumpNext = () => {
          if (streamState.cancelled || !activeAiStreams.has(requestId)) {
            return;
          }
          if (index < tokens.length) {
            const delta = tokens[index] ?? '';
            index += 1;
            streamState.fullText += delta;
            listeners.aiStreamChunk.forEach((cb) =>
              cb({
                requestId,
                delta,
                fullText: streamState.fullText,
                seq: index,
                provider,
                model,
              })
            );
            streamState.timer = setTimeout(pumpNext, 25);
            return;
          }
          activeAiStreams.delete(requestId);
          listeners.aiStreamDone.forEach((cb) =>
            cb({
              requestId,
              ok: true,
              fullText: streamState.fullText,
              cancelled: false,
              provider,
              model,
            })
          );
        };
        streamState.timer = setTimeout(pumpNext, 25);

        return {
          ok: true,
          requestId,
          streaming: true,
          provider,
          model,
        };
      },
      async summarizeTab(tabId) {
        const t = tabs.find((x) => x.id === tabId);
        return {
          ok: true,
          message: `Summary unavailable in standalone preview for "${t?.title ?? tabId}".`,
          provider: settings.aiProvider,
          model: settings.aiModel,
        };
      },
      async listModels() {
        return { ok: true, models: ['llama3.2', 'qwen3.5:9b'] };
      },
      async cancel(requestId?: string) {
        const cancelOne = (id: string) => {
          const entry = activeAiStreams.get(id);
          if (!entry) return;
          entry.cancelled = true;
          if (entry.timer !== null) {
            clearTimeout(entry.timer);
            entry.timer = null;
          }
          activeAiStreams.delete(id);
          listeners.aiStreamDone.forEach((cb) =>
            cb({
              requestId: id,
              ok: false,
              fullText: entry.fullText,
              cancelled: true,
              provider: entry.provider,
              model: entry.model,
              error: 'Request cancelled',
            })
          );
        };
        if (requestId) {
          cancelOne(requestId);
        } else {
          for (const id of Array.from(activeAiStreams.keys())) {
            cancelOne(id);
          }
        }
        return true;
      },
    },
    updater: {
      async getState(): Promise<AppUpdateState> {
        return {
          status: 'idle',
          currentVersion: APP_VERSION,
          downloadedBytes: 0,
          totalBytes: 0,
          percent: 0,
          sha256Verified: false,
        };
      },
      async check(): Promise<AppUpdateState> {
        return {
          status: 'up-to-date',
          currentVersion: APP_VERSION,
          latestVersion: APP_VERSION,
          downloadedBytes: 0,
          totalBytes: 0,
          percent: 0,
          sha256Verified: false,
          checkedAt: Date.now(),
        };
      },
      async download(): Promise<AppUpdateState> {
        return {
          status: 'error',
          currentVersion: APP_VERSION,
          downloadedBytes: 0,
          totalBytes: 0,
          percent: 0,
          sha256Verified: false,
          error: 'Self-update download is only available in the native Windows app.',
        };
      },
      async installAndRestart() {
        return { ok: false };
      },
    },
    tunnel: {
      async getStatus(): Promise<TunnelStatus> {
        return { ...tunnelStatus };
      },
      async getConfig(): Promise<TunnelConfig> {
        return {
          ...tunnelConfig,
          torBridges: [...(tunnelConfig.torBridges ?? [])],
        };
      },
      async setMode(mode: TunnelMode): Promise<TunnelStatus> {
        applyTunnelModeState(mode);
        emitSettings();
        return { ...tunnelStatus };
      },
      async updateConfig(patch: Partial<TunnelConfig>): Promise<TunnelStatus> {
        const next = sanitizeTunnelConfig({ ...tunnelConfig, ...patch });
        tunnelConfig = next;
        settings = { ...settings, tunnel: { ...tunnelConfig } };
        if (patch.mode !== undefined) {
          applyTunnelModeState(next.mode);
        } else {
          const display = formatRedactedProxyDisplay(tunnelConfig.customProxyUrl ?? '');
          tunnelStatus = {
            ...tunnelStatus,
            state:
              tunnelStatus.mode === 'proxy'
                ? display
                  ? 'connected'
                  : 'error'
                : tunnelStatus.state,
            lastError:
              tunnelStatus.mode === 'proxy'
                ? display
                  ? null
                  : 'Configure a valid SOCKS5 or HTTP/HTTPS proxy URL'
                : tunnelStatus.lastError,
            dpiActive: tunnelStatus.mode === 'fast-dpi' && Boolean(tunnelConfig.dpiSplitSni),
            torExitCountry: tunnelConfig.torExitCountry ?? '',
            customProxyDisplay: display,
            onionSupported: true,
            firstPartyIsolation: true,
            torBridges: [...(tunnelConfig.torBridges ?? [])],
            torEphemeralPrivate: Boolean(tunnelConfig.torEphemeralPrivate),
            quicDirect: tunnelStatus.mode === 'off',
          };
          emitTunnelStatus();
        }
        emitSettings();
        return { ...tunnelStatus };
      },
      async newTorCircuit(): Promise<{ ok: boolean }> {
        if (tunnelStatus.mode !== 'tor') {
          return { ok: false };
        }
        tunnelStatus = {
          ...tunnelStatus,
          torCircuitGeneration: (tunnelStatus.torCircuitGeneration ?? 1) + 1,
        };
        return { ok: true };
      },
      async testConnection(): Promise<TunnelTestResult> {
        if (tunnelStatus.mode === 'proxy' && !tunnelStatus.customProxyDisplay) {
          return {
            ok: false,
            mode: 'proxy',
            latencyMs: null,
            dohOk: false,
            message: 'Configure a valid SOCKS5 or HTTP/HTTPS proxy URL',
            dohLatencyMs: null,
            dohProvider: tunnelStatus.dohProvider,
            proxyReachable: true,
          };
        }
        const latencyMs =
          tunnelStatus.mode === 'tor'
            ? 240
            : tunnelStatus.mode === 'proxy'
              ? 65
              : tunnelStatus.mode === 'fast-dpi'
                ? 28
                : tunnelStatus.mode === 'doh'
                  ? 21
                  : 16;
        const dohLatencyMs = tunnelStatus.dohEnabled ? 18 : null;
        return {
          ok: true,
          mode: tunnelStatus.mode,
          latencyMs,
          dohOk: true,
          dohLatencyMs,
          dohProvider: tunnelStatus.dohProvider,
          proxyReachable: true,
          message:
            tunnelStatus.mode === 'off'
              ? 'Direct connection OK (preview)'
              : `${tunnelStatus.mode} tunnel connection OK (preview)`,
        };
      },
    },
    shortcuts: {
      async setRecording(_recording: boolean) {
        // Preview fallback no-op
      },
    },
    clipboard: {
      async writeSensitive(text: string): Promise<boolean> {
        if (!text || typeof navigator === 'undefined' || !navigator.clipboard?.writeText) {
          return false;
        }
        try {
          await navigator.clipboard.writeText(text);
          return true;
        } catch {
          return false;
        }
      },
      async clearIfMatches(expected: string): Promise<boolean> {
        if (!expected || typeof navigator === 'undefined' || !navigator.clipboard?.writeText) {
          return false;
        }
        try {
          if (typeof navigator.clipboard.readText !== 'function') {
            return false;
          }
          const current = await navigator.clipboard.readText();
          if (current !== expected) {
            return false;
          }
          await navigator.clipboard.writeText('');
          return true;
        } catch {
          return false;
        }
      },
    },
    sync: {
      async getStatus(): Promise<SyncStatus> {
        return { ...syncStatus };
      },
      async setupKey(passphraseOrSecret: string, isRecoverySecret = false): Promise<SyncSetupResult> {
        const trimmed = passphraseOrSecret.trim();
        if (!isRecoverySecret && passphraseOrSecret.length < 12) {
          return {
            ok: false,
            status: { ...syncStatus },
            error: 'Sync passphrase must be at least 12 characters',
          };
        }
        const generated =
          isRecoverySecret && !trimmed
            ? 'AETHER-11223344-55667788-99AABBCC-DDEEFF00-11223344-55667788-99AABBCC-DDEEFF00-A1B2'
            : undefined;
        syncStatus = {
          ...syncStatus,
          configured: true,
          namespaceId: '0123456789abcdef0123456789abcdef',
          lastError: null,
        };
        emitSyncStatus();
        return {
          ok: true,
          status: { ...syncStatus },
          ...(generated ? { recoverySecret: generated } : {}),
        };
      },
      async configure(config: SyncConfigPatch): Promise<SyncStatus> {
        if (config.endpointUrl !== undefined) {
          const ep = config.endpointUrl?.trim() ?? '';
          if (ep && !ep.toLowerCase().startsWith('https://')) {
            throw new Error('Sync endpoint URL must use https://');
          }
          syncStatus = { ...syncStatus, endpointUrl: ep || null };
        }
        if (config.bearerToken !== undefined) {
          syncStatus = {
            ...syncStatus,
            hasBearerToken: Boolean(config.bearerToken && config.bearerToken.trim().length > 0),
          };
        }
        if (config.collections) {
          syncStatus = {
            ...syncStatus,
            collections: { ...syncStatus.collections, ...config.collections },
          };
        }
        emitSyncStatus();
        return { ...syncStatus };
      },
      async exportBundle(filePath: string, passphrase?: string): Promise<SyncOperationResult> {
        if (!syncStatus.configured && (!passphrase || passphrase.length < 12)) {
          return {
            ok: false,
            revision: syncStatus.revision,
            mergedCounts: { bookmarks: 0, settings: 0, workspaces: 0, readingList: 0 },
            error: 'Configure a Sync Passphrase or provide an export passphrase',
            status: { ...syncStatus },
          };
        }
        syncStatus = {
          ...syncStatus,
          revision: syncStatus.revision + 1,
          lastSyncAt: Date.now(),
          lastError: null,
        };
        emitSyncStatus();
        return {
          ok: true,
          revision: syncStatus.revision,
          mergedCounts: {
            bookmarks: syncStatus.collections.bookmarks ? bookmarks.length : 0,
            settings: syncStatus.collections.settings ? 1 : 0,
            workspaces: syncStatus.collections.workspaces
              ? workspaces.filter((w) => !w.isPrivate).length
              : 0,
            readingList: syncStatus.collections.readingList ? readingList.length : 0,
          },
          filePath: filePath || 'aether-sync-backup.aethersync',
          status: { ...syncStatus },
        };
      },
      async importBundle(filePath: string, passphrase?: string): Promise<SyncOperationResult> {
        if (!syncStatus.configured && (!passphrase || passphrase.length < 12)) {
          return {
            ok: false,
            revision: syncStatus.revision,
            mergedCounts: { bookmarks: 0, settings: 0, workspaces: 0, readingList: 0 },
            error: 'Provide the bundle passphrase or configure sync first',
            status: { ...syncStatus },
          };
        }
        syncStatus = {
          ...syncStatus,
          revision: syncStatus.revision + 1,
          lastSyncAt: Date.now(),
          lastError: null,
        };
        emitSyncStatus();
        return {
          ok: true,
          revision: syncStatus.revision,
          mergedCounts: {
            bookmarks: bookmarks.length,
            settings: 1,
            workspaces: workspaces.filter((w) => !w.isPrivate).length,
            readingList: readingList.length,
          },
          filePath: filePath || 'aether-sync-backup.aethersync',
          status: { ...syncStatus },
        };
      },
      async runNow(): Promise<SyncOperationResult> {
        if (!syncStatus.configured || !syncStatus.endpointUrl) {
          return {
            ok: false,
            revision: syncStatus.revision,
            mergedCounts: { bookmarks: 0, settings: 0, workspaces: 0, readingList: 0 },
            error: 'Configure sync key and HTTPS endpoint first',
            status: { ...syncStatus },
          };
        }
        syncStatus = {
          ...syncStatus,
          revision: syncStatus.revision + 1,
          lastSyncAt: Date.now(),
          lastError: null,
        };
        emitSyncStatus();
        return {
          ok: true,
          revision: syncStatus.revision,
          mergedCounts: {
            bookmarks: bookmarks.length,
            settings: 1,
            workspaces: workspaces.filter((w) => !w.isPrivate).length,
            readingList: readingList.length,
          },
          status: { ...syncStatus },
        };
      },
      async disconnect(_wipeLocalState = false): Promise<SyncStatus> {
        syncStatus = {
          ...syncStatus,
          configured: false,
          namespaceId: null,
          revision: 0,
          endpointUrl: null,
          hasBearerToken: false,
          lastSyncAt: null,
          lastError: null,
          syncing: false,
        };
        emitSyncStatus();
        return { ...syncStatus };
      },
      async createPairing(): Promise<SyncPairingResult> {
        return {
          ok: true,
          code: 'AE7H9R',
          expiresAt: Date.now() + 300_000,
        };
      },
      async joinPairing(code: string) {
        const clean = code.trim().toUpperCase().replace(/[^0-9A-Z]/g, '');
        if (clean.length !== 6) {
          return {
            ok: false,
            revision: syncStatus.revision,
            mergedCounts: { bookmarks: 0, settings: 0, workspaces: 0, readingList: 0 },
            error: 'Invalid 6-character pairing code',
            status: { ...syncStatus },
          };
        }
        syncStatus = {
          ...syncStatus,
          configured: true,
          tier: syncStatus.tier ?? 'tier1-spake2',
          revision: syncStatus.revision + 1,
          lastSyncAt: Date.now(),
        };
        emitSyncStatus();
        return {
          ok: true,
          revision: syncStatus.revision,
          mergedCounts: { bookmarks: bookmarks.length, settings: 1, workspaces: 1, readingList: 0 },
          status: { ...syncStatus },
        };
      },
      async setTier(
        tier: SyncTier,
        config?: { byocProvider?: ByocProvider; byocPath?: string; endpointUrl?: string }
      ) {
        syncStatus = {
          ...syncStatus,
          tier,
          byocProvider: tier === 'tier2-byoc' ? (config?.byocProvider ?? 'onedrive') : null,
          ...(config?.byocPath !== undefined ? { byocPath: config.byocPath } : {}),
          ...(config?.endpointUrl !== undefined ? { endpointUrl: config.endpointUrl } : {}),
        } as SyncStatus;
        emitSyncStatus();
        return { ...syncStatus };
      },
      async byocPickFolder(initialDir?: string): Promise<FolderPickResult> {
        const chosen = initialDir?.trim() || 'C:\\Users\\Demo\\OneDrive\\Apps\\Aether';
        syncStatus = {
          ...syncStatus,
          tier: 'tier2-byoc',
          byocPath: chosen,
        } as SyncStatus;
        emitSyncStatus();
        return { canceled: false, path: chosen };
      },
      async byocSyncNow(folderPath?: string) {
        const resolved =
          folderPath?.trim() ||
          ((syncStatus as SyncStatus & { byocPath?: string }).byocPath ?? '');
        if (!resolved) {
          return {
            ok: false,
            revision: syncStatus.revision,
            mergedCounts: { bookmarks: 0, settings: 0, workspaces: 0, readingList: 0 },
            error: 'No BYOC sync folder configured. Choose a folder first.',
            status: { ...syncStatus },
          };
        }
        if (!syncStatus.configured) {
          return {
            ok: false,
            revision: syncStatus.revision,
            mergedCounts: { bookmarks: 0, settings: 0, workspaces: 0, readingList: 0 },
            error: 'Configure a Sync Passphrase or Recovery Code first.',
            status: { ...syncStatus },
          };
        }
        syncStatus = {
          ...syncStatus,
          tier: 'tier2-byoc',
          revision: syncStatus.revision + 1,
          lastSyncAt: Date.now(),
          lastError: null,
        };
        emitSyncStatus();
        return {
          ok: true,
          revision: syncStatus.revision,
          mergedCounts: { bookmarks: bookmarks.length, settings: 0, workspaces: 0, readingList: 0 },
          filePath: resolved,
          deltasPulled: 0,
          deltaPushed: 'AetherSyncV2/deltas/preview-device-1/0001.delta.enc',
          checkpointApplied: null,
          status: { ...syncStatus },
        };
      },
    },
    pilot: {
      async setPosture(posture: AiPosture) {
        pilotPosture = posture;
        settings = { ...settings, aiPosture: posture };
        if (posture === 'pure') {
          pendingCheckpoint = null;
        }
        emitSettings();
        emitPilotStatus();
        return getPilotStatusSnapshot();
      },
      async getStatus() {
        return getPilotStatusSnapshot();
      },
      async checkpointApprove(challengeId: string) {
        if (pendingCheckpoint?.id !== challengeId) return { ok: false };
        pendingCheckpoint = null;
        listeners.pilotCheckpoint.forEach((cb) => cb(null));
        emitPilotStatus();
        return { ok: true };
      },
      async checkpointReject(challengeId: string) {
        if (pendingCheckpoint?.id !== challengeId) return { ok: false };
        pendingCheckpoint = null;
        listeners.pilotCheckpoint.forEach((cb) => cb(null));
        emitPilotStatus();
        return { ok: true };
      },
      async tidyTabs(workspaceId = activeWorkspaceId): Promise<PilotTidyResult> {
        const wsTabs = tabs.filter((t) => t.workspaceId === workspaceId && !t.isPrivate);
        const byDomain = new Map<string, string[]>();
        for (const t of wsTabs) {
          const host = getHostname(t.url) || 'General';
          const list = byDomain.get(host) ?? [];
          list.push(t.id);
          byDomain.set(host, list);
        }
        const colors: TabGroupColor[] = ['indigo', 'emerald', 'cyan', 'amber', 'violet'];
        let i = 0;
        const groups = Array.from(byDomain.entries())
          .filter(([, ids]) => ids.length >= 2)
          .map(([name, tabIds]) => ({
            name,
            color: colors[i++ % colors.length] ?? 'indigo',
            tabIds,
          }));
        return { ok: true, groups };
      },
      async generateBoost(origin: string, prompt: string): Promise<PilotBoostResult> {
        return {
          ok: true,
          origin,
          css: `/* Generated boost for ${prompt.slice(0, 48)} */\nbody { line-height: 1.65; }`,
        };
      },
      async memoryList(query?: string) {
        const q = query?.trim().toLowerCase() ?? '';
        if (!q) return [...pilotMemories];
        return pilotMemories.filter(
          (f) =>
            f.key.toLowerCase().includes(q) ||
            f.value.toLowerCase().includes(q) ||
            f.tags.some((t) => t.toLowerCase().includes(q))
        );
      },
      async memoryUpsert(fact) {
        const now = Math.floor(Date.now() / 1000);
        const existing = fact.id ? pilotMemories.find((m) => m.id === fact.id) : undefined;
        if (existing) {
          const updated: MemoryFact = {
            ...existing,
            key: fact.key.trim(),
            value: fact.value.trim(),
            tags: fact.tags ?? existing.tags,
            userVerified: true,
            updatedAtUnix: now,
          };
          pilotMemories = pilotMemories.map((m) => (m.id === updated.id ? updated : m));
          return updated;
        }
        const created: MemoryFact = {
          id: nextId('mem'),
          key: fact.key.trim(),
          value: fact.value.trim(),
          sourceOrigin: fact.sourceOrigin ?? null,
          tags: fact.tags ?? [],
          userVerified: fact.userVerified ?? true,
          createdAtUnix: now,
          updatedAtUnix: now,
        };
        pilotMemories = [...pilotMemories, created];
        return created;
      },
      async memoryDelete(id: string) {
        const before = pilotMemories.length;
        pilotMemories = pilotMemories.filter((m) => m.id !== id);
        return pilotMemories.length < before;
      },
    },
    pwa: {
      async inspectManifest(url: string): Promise<PwaManifestSummary | null> {
        try {
          const parsed = new URL(url);
          if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return null;
          return {
            appId: `pwa-${parsed.hostname.replace(/[^a-z0-9]/gi, '').slice(0, 12)}`,
            manifestUrl: `${parsed.origin}/manifest.webmanifest`,
            startUrl: parsed.origin,
            scope: `${parsed.origin}/`,
            name: parsed.hostname,
            display: 'standalone',
            windowControlsOverlay: false,
            workspaceId: activeWorkspaceId,
          };
        } catch {
          return null;
        }
      },
      async installApp(
        manifestUrlOrSummary: string | PwaManifestSummary,
        workspaceId = activeWorkspaceId
      ): Promise<PwaManifestSummary> {
        let app: PwaManifestSummary;
        if (typeof manifestUrlOrSummary !== 'string') {
          app = {
            ...manifestUrlOrSummary,
            workspaceId,
            installedAt: Date.now(),
          };
        } else {
          const inspected = await this.inspectManifest(manifestUrlOrSummary);
          if (!inspected) {
            throw new Error('Invalid PWA manifest URL');
          }
          app = { ...inspected, workspaceId, installedAt: Date.now() };
        }
        installedPwas = [...installedPwas.filter((a) => a.appId !== app.appId), app];
        emitPwaApps();
        return app;
      },
    },
    mods: {
      async list() {
        return [...modsList];
      },
      async save(mod: AetherModManifest) {
        const exists = modsList.some((m) => m.id === mod.id);
        modsList = exists
          ? modsList.map((m) => (m.id === mod.id ? { ...mod } : m))
          : [...modsList, { ...mod }];
        settings = { ...settings, aetherMods: [...modsList] };
        emitMods();
        emitSettings();
        return [...modsList];
      },
      async toggle(id: string, enabled: boolean) {
        modsList = modsList.map((m) => (m.id === id ? { ...m, enabled } : m));
        settings = { ...settings, aetherMods: [...modsList] };
        emitMods();
        emitSettings();
        return [...modsList];
      },
      async remove(id: string) {
        modsList = modsList.filter((m) => m.id !== id);
        settings = { ...settings, aetherMods: [...modsList] };
        emitMods();
        emitSettings();
        return [...modsList];
      },
    },
    on: {
      tabsUpdated(cb) {
        listeners.tabs.add(cb);
        return () => listeners.tabs.delete(cb);
      },
      groupsUpdated(cb) {
        listeners.groups.add(cb);
        return () => listeners.groups.delete(cb);
      },
      workspacesUpdated(cb) {
        listeners.workspaces.add(cb);
        return () => listeners.workspaces.delete(cb);
      },
      splitViewUpdated(cb) {
        listeners.split.add(cb);
        return () => listeners.split.delete(cb);
      },
      windowStateUpdated(cb) {
        listeners.window.add(cb);
        return () => listeners.window.delete(cb);
      },
      settingsUpdated(cb) {
        listeners.settings.add(cb);
        return () => listeners.settings.delete(cb);
      },
      metricsUpdated(cb) {
        listeners.metrics.add(cb);
        return () => listeners.metrics.delete(cb);
      },
      tabMetricsUpdated(cb) {
        listeners.tabMetrics.add(cb);
        return () => listeners.tabMetrics.delete(cb);
      },
      downloadsUpdated(cb) {
        listeners.downloads.add(cb);
        return () => listeners.downloads.delete(cb);
      },
      shieldStatsUpdated(cb) {
        listeners.shieldStats.add(cb);
        return () => listeners.shieldStats.delete(cb);
      },
      shieldBlockedRequest: noopUnsub,
      findInPageResult: noopUnsub,
      shortcutTriggered: noopUnsub,
      openCommandPalette(cb) {
        listeners.openCommandPalette.add(cb);
        return () => listeners.openCommandPalette.delete(cb);
      },
      zapperSelected(cb) {
        listeners.zapperSelected.add(cb);
        return () => listeners.zapperSelected.delete(cb);
      },
      statusBarText: noopUnsub,
      dismissOverlays: noopUnsub,
      translateState: noopUnsub,
      vaultStatus(cb) {
        listeners.vaultStatus.add(cb);
        return () => listeners.vaultStatus.delete(cb);
      },
      vaultPasswordPrompt: noopUnsub,
      vaultAutofillState: noopUnsub,
      vaultCardsUpdated(cb) {
        listeners.vaultCards.add(cb);
        return () => listeners.vaultCards.delete(cb);
      },
      vaultAddressesUpdated(cb) {
        listeners.vaultAddresses.add(cb);
        return () => listeners.vaultAddresses.delete(cb);
      },
      inlineAutofillRequested(cb) {
        listeners.inlineAutofill.add(cb);
        return () => listeners.inlineAutofill.delete(cb);
      },
      extensionsUpdated(cb) {
        listeners.extensions.add(cb);
        return () => listeners.extensions.delete(cb);
      },
      profilesUpdated(cb) {
        listeners.profiles.add(cb);
        return () => listeners.profiles.delete(cb);
      },
      sidebarUpdated(cb) {
        listeners.sidebar.add(cb);
        return () => listeners.sidebar.delete(cb);
      },
      permissionPrompt: noopUnsub,
      appUpdateState: noopUnsub,
      tunnelStatusChanged(cb) {
        listeners.tunnelStatus.add(cb);
        return () => listeners.tunnelStatus.delete(cb);
      },
      tabDropPreview: noopUnsub,
      tabUnresponsive: noopUnsub,
      aiStreamChunk(cb) {
        listeners.aiStreamChunk.add(cb);
        return () => listeners.aiStreamChunk.delete(cb);
      },
      aiStreamDone(cb) {
        listeners.aiStreamDone.add(cb);
        return () => listeners.aiStreamDone.delete(cb);
      },
      syncStatusUpdated(cb) {
        listeners.syncStatus.add(cb);
        return () => listeners.syncStatus.delete(cb);
      },
      glanceUpdated(cb) {
        listeners.glance.add(cb);
        return () => listeners.glance.delete(cb);
      },
      foldersUpdated(cb) {
        listeners.folders.add(cb);
        return () => listeners.folders.delete(cb);
      },
      modsUpdated(cb) {
        listeners.mods.add(cb);
        return () => listeners.mods.delete(cb);
      },
      pilotCheckpoint(cb) {
        listeners.pilotCheckpoint.add(cb);
        return () => listeners.pilotCheckpoint.delete(cb);
      },
      pilotStatusUpdated(cb) {
        listeners.pilotStatus.add(cb);
        return () => listeners.pilotStatus.delete(cb);
      },
      pwaAppsUpdated(cb) {
        listeners.pwaApps.add(cb);
        return () => listeners.pwaApps.delete(cb);
      },
      spaceRouted(cb) {
        listeners.spaceRouted.add(cb);
        return () => listeners.spaceRouted.delete(cb);
      },
      spaceRoutePrompt(cb) {
        listeners.spaceRoutePrompt.add(cb);
        return () => listeners.spaceRoutePrompt.delete(cb);
      },
    },
  };
}
