/// <reference types="vite/client" />
import {
  DEFAULT_SETTINGS,
  DEFAULT_SHIELD_CONFIG,
  DEFAULT_TUNNEL_CONFIG,
  DEFAULT_WORKSPACES,
} from '@shared/constants';
import type {
  BrowserSettings,
  ExtensionsManifest,
  ProfilesManifest,
  Tab,
  Workspace,
} from '@shared/types';
import type { ShieldConfig, TunnelConfig, TunnelMode } from '@shared/security-types';
import { getHostname } from '../../utils/format';
import {
  BOOSTS_STORAGE_KEY,
  NOTES_KEY,
  READING_LIST_KEY,
  SESSIONS_STORAGE_KEY,
  formatRedactedProxyDisplay,
  logPreviewDebug,
  normalizeTunnelMode,
  readStorageJson,
} from './helpers';
import {
  createEmptyPreviewListeners,
  createSeedBookmarks,
  createSeedFilterListsState,
  createSeedHistory,
  createSeedPilotSkills,
  createSeedProfilesManifest,
  createSeedShieldStats,
  createSeedSyncStatus,
  createSeedTabs,
  createSeedTunnelStatus,
  createSeedVoiceState,
} from './stateSeed';
import type { PreviewFallbackState } from './stateTypes';

export {
  BOOSTS_STORAGE_KEY,
  NOTES_KEY,
  READING_LIST_KEY,
  SESSIONS_STORAGE_KEY,
  clamp,
  detectCardBrand,
  formatRedactedProxyDisplay,
  logPreviewDebug,
  normalizeForgetfulDomain,
  normalizeTunnelMode,
  previewInternalTitle,
  previewTitleForUrl,
  readStorageJson,
  resolveNavigationTarget,
  sanitizeCustomProxyUrl,
  sanitizeTorBridges,
  sanitizeTunnelConfig,
  writeStorageJson,
} from './helpers';

export type {
  ActiveAiStreamEntry,
  PreviewFallbackState,
  PreviewListeners,
  PreviewSyncStatus,
  StoredPreviewApiSecret,
  StoredPreviewSshKey,
} from './stateTypes';

function applyTunnelMode(state: PreviewFallbackState, mode: TunnelMode): void {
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
}

export function createInitialPreviewState(): PreviewFallbackState {
  let idSeq = 0;
  const nextId = (prefix: string) => `${prefix}-${Date.now()}-${++idSeq}`;
  const workspaces: Workspace[] = structuredClone(DEFAULT_WORKSPACES);
  const activeWorkspaceId = workspaces[0]?.id ?? 'ws-default';
  const shieldConfig: ShieldConfig = structuredClone(DEFAULT_SHIELD_CONFIG);
  const tunnelConfig: TunnelConfig = { ...DEFAULT_TUNNEL_CONFIG };
  const settings: BrowserSettings = {
    ...structuredClone(DEFAULT_SETTINGS),
    tunnel: { ...tunnelConfig },
  };
  const tabs: Tab[] = createSeedTabs(activeWorkspaceId);
  const listeners = createEmptyPreviewListeners();

  const notesText = (() => {
    try {
      return typeof localStorage !== 'undefined' ? (localStorage.getItem(NOTES_KEY) ?? '') : '';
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
    workspaceLanes: new Map(),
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
    pilotSkills: createSeedPilotSkills(),
    workExpeditions: [],
    workCanvases: new Map(),
    activeWorkExpeditionId: null,
    scheduledTasks: [],
    voiceState: createSeedVoiceState(),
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
    bookmarks: createSeedBookmarks(),
    history: createSeedHistory(),
    downloads: [],
    shieldConfig,
    tunnelConfig,
    tunnelStatus: createSeedTunnelStatus(shieldConfig),
    shieldStats: createSeedShieldStats(),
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
    vaultPasskeys: new Map(),
    vaultSshKeys: new Map(),
    vaultApiSecrets: new Map(),
    extensionsList: [],
    profilesManifest: createSeedProfilesManifest(),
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
    filterListsState: createSeedFilterListsState(),
    syncStatus: createSeedSyncStatus(),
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
      passkeysCount: state.vaultPasskeys.size,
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
    applyTunnelModeState: (mode: TunnelMode) => applyTunnelMode(state, mode),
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
