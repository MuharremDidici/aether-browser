import { BOOKMARKS_BAR_FOLDER_ID, INTERNAL_NEW_TAB_URL } from '@shared/constants';
import type {
  Bookmark,
  FilterListsStatus,
  HistoryEntry,
  PilotSkillManifest,
  ProfilesManifest,
  Tab,
  VoiceSessionState,
} from '@shared/types';
import type { ShieldConfig, ShieldStats, TunnelStatus } from '@shared/security-types';
import type { PreviewListeners, PreviewSyncStatus } from './stateTypes';

export function createEmptyPreviewListeners(): PreviewListeners {
  return {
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
    chromeThemeChanged: new Set(),
    fullscreenChanged: new Set(),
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
}

export function createSeedTabs(activeWorkspaceId: string): Tab[] {
  return [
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
}

export function createSeedPilotSkills(): PilotSkillManifest[] {
  return [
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
  ];
}

export function createSeedBookmarks(): Bookmark[] {
  return [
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
}

export function createSeedHistory(): HistoryEntry[] {
  return [
    {
      id: 'h-1',
      url: 'https://github.com',
      title: 'GitHub',
      visitCount: 5,
      lastVisitedAt: Date.now() - 300_000,
    },
  ];
}

export function createSeedTunnelStatus(shieldConfig: ShieldConfig): TunnelStatus {
  return {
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
    torEphemeralPrivate: true,
    quicDirect: true,
  };
}

export function createSeedShieldStats(): ShieldStats {
  return {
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
}

export function createSeedProfilesManifest(): ProfilesManifest {
  return {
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
}

export function createSeedFilterListsState(): FilterListsStatus {
  return {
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
}

export function createSeedSyncStatus(): PreviewSyncStatus {
  return {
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
}

export function createSeedVoiceState(): VoiceSessionState {
  return {
    enabled: false,
    modelId: 'ggml-base.en.bin',
    capturing: false,
    localOnly: true,
    modelInstalled: false,
    binaryAvailable: false,
    modelPath: null,
    lastTranscript: null,
    error: null,
  };
}
