import type { AetherAPI } from '@shared/ipc';
import type { ByocProvider, SyncPairingResult, SyncTier } from '@shared/types';
import type {
  FolderPickResult,
  SyncConfigPatch,
  SyncOperationResult,
  SyncSetupResult,
  SyncStatus,
  TunnelConfig,
  TunnelMode,
  TunnelStatus,
  TunnelTestResult,
} from '@shared/security-types';
import {
  formatRedactedProxyDisplay,
  logPreviewDebug,
  sanitizeTunnelConfig,
  type PreviewFallbackState,
} from './state';

export type PreviewSecurityDomain = Required<
  Pick<AetherAPI, 'tunnel' | 'sync' | 'clipboard'>
>;

export function createSecurityDomain(state: PreviewFallbackState): PreviewSecurityDomain {
  return {
    tunnel: {
      async getStatus(): Promise<TunnelStatus> {
        return { ...state.tunnelStatus };
      },
      async getConfig(): Promise<TunnelConfig> {
        return {
          ...state.tunnelConfig,
          torBridges: [...(state.tunnelConfig.torBridges ?? [])],
        };
      },
      async setMode(mode: TunnelMode): Promise<TunnelStatus> {
        state.applyTunnelModeState(mode);
        state.emitSettings();
        return { ...state.tunnelStatus };
      },
      async updateConfig(patch: Partial<TunnelConfig>): Promise<TunnelStatus> {
        const next = sanitizeTunnelConfig({ ...state.tunnelConfig, ...patch });
        state.tunnelConfig = next;
        state.settings = { ...state.settings, tunnel: { ...state.tunnelConfig } };
        if (patch.mode !== undefined) {
          state.applyTunnelModeState(next.mode);
        } else {
          const display = formatRedactedProxyDisplay(state.tunnelConfig.customProxyUrl ?? '');
          state.tunnelStatus = {
            ...state.tunnelStatus,
            state:
              state.tunnelStatus.mode === 'proxy'
                ? display
                  ? 'connected'
                  : 'error'
                : state.tunnelStatus.state,
            lastError:
              state.tunnelStatus.mode === 'proxy'
                ? display
                  ? null
                  : 'Configure a valid SOCKS5 or HTTP/HTTPS proxy URL'
                : state.tunnelStatus.lastError,
            dpiActive:
              state.tunnelStatus.mode === 'fast-dpi' && Boolean(state.tunnelConfig.dpiSplitSni),
            torExitCountry: state.tunnelConfig.torExitCountry ?? '',
            customProxyDisplay: display,
            onionSupported: true,
            firstPartyIsolation: true,
            torBridges: [...(state.tunnelConfig.torBridges ?? [])],
            torEphemeralPrivate: Boolean(state.tunnelConfig.torEphemeralPrivate),
            quicDirect: state.tunnelStatus.mode === 'off',
          };
          state.emitTunnelStatus();
        }
        state.emitSettings();
        return { ...state.tunnelStatus };
      },
      async newTorCircuit(): Promise<{ ok: boolean }> {
        if (state.tunnelStatus.mode !== 'tor') {
          return { ok: false };
        }
        state.tunnelStatus = {
          ...state.tunnelStatus,
          torCircuitGeneration: (state.tunnelStatus.torCircuitGeneration ?? 1) + 1,
        };
        state.emitTunnelStatus();
        return { ok: true };
      },
      async testConnection(): Promise<TunnelTestResult> {
        if (state.tunnelStatus.mode === 'proxy' && !state.tunnelStatus.customProxyDisplay) {
          return {
            ok: false,
            mode: 'proxy',
            latencyMs: null,
            dohOk: false,
            message: 'Configure a valid SOCKS5 or HTTP/HTTPS proxy URL',
            dohLatencyMs: null,
            dohProvider: state.tunnelStatus.dohProvider,
            proxyReachable: true,
          };
        }
        const latencyMs =
          state.tunnelStatus.mode === 'tor'
            ? 240
            : state.tunnelStatus.mode === 'proxy'
              ? 65
              : state.tunnelStatus.mode === 'fast-dpi'
                ? 28
                : state.tunnelStatus.mode === 'doh'
                  ? 21
                  : 16;
        const dohLatencyMs = state.tunnelStatus.dohEnabled ? 18 : null;
        return {
          ok: true,
          mode: state.tunnelStatus.mode,
          latencyMs,
          dohOk: true,
          dohLatencyMs,
          dohProvider: state.tunnelStatus.dohProvider,
          proxyReachable: true,
          message:
            state.tunnelStatus.mode === 'off'
              ? 'Direct connection OK (preview)'
              : `${state.tunnelStatus.mode} tunnel connection OK (preview)`,
        };
      },
      async getWorkspaceLanes() {
        return Array.from(state.workspaceLanes.values()).map((lane) => ({
          ...lane,
          ...(lane.customProxyUrl
            ? { customProxyUrl: formatRedactedProxyDisplay(lane.customProxyUrl) || null }
            : {}),
        }));
      },
      async setWorkspaceLane(policy) {
        const wsId = policy.workspaceId.trim();
        if (!wsId) {
          throw new Error('Invalid or missing workspaceId');
        }
        const stored = {
          ...policy,
          workspaceId: wsId,
        };
        state.workspaceLanes.set(wsId.toLowerCase(), stored);
        let changed = false;
        state.workspaces = state.workspaces.map((ws) => {
          if (ws.id.toLowerCase() === wsId.toLowerCase() && ws.routeMode !== stored.mode) {
            changed = true;
            return { ...ws, routeMode: stored.mode };
          }
          return ws;
        });
        if (changed) {
          state.emitWorkspaces();
        }
        return {
          ...stored,
          ...(stored.customProxyUrl
            ? { customProxyUrl: formatRedactedProxyDisplay(stored.customProxyUrl) || null }
            : {}),
        };
      },
      async removeWorkspaceLane(workspaceId: string) {
        const wsId = workspaceId.trim();
        const removed = state.workspaceLanes.delete(wsId.toLowerCase());
        let changed = false;
        state.workspaces = state.workspaces.map((ws) => {
          if (ws.id.toLowerCase() === wsId.toLowerCase() && ws.routeMode !== 'direct') {
            changed = true;
            return { ...ws, routeMode: 'direct' };
          }
          return ws;
        });
        if (changed) {
          state.emitWorkspaces();
        }
        return { ok: removed, workspaceId: wsId };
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
        } catch (err) {
          logPreviewDebug('clipboard', err);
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
        } catch (err) {
          logPreviewDebug('clipboard', err);
          return false;
        }
      },
    },
    sync: {
      async getStatus(): Promise<SyncStatus> {
        return { ...state.syncStatus };
      },
      async setupKey(passphraseOrSecret: string, isRecoverySecret = false): Promise<SyncSetupResult> {
        const trimmed = passphraseOrSecret.trim();
        if (!isRecoverySecret && passphraseOrSecret.length < 12) {
          return {
            ok: false,
            status: { ...state.syncStatus },
            error: 'Sync passphrase must be at least 12 characters',
          };
        }
        const generated =
          isRecoverySecret && !trimmed
            ? 'AETHER-11223344-55667788-99AABBCC-DDEEFF00-11223344-55667788-99AABBCC-DDEEFF00-A1B2'
            : undefined;
        state.syncStatus = {
          ...state.syncStatus,
          configured: true,
          namespaceId: '0123456789abcdef0123456789abcdef',
          lastError: null,
        };
        state.emitSyncStatus();
        return {
          ok: true,
          status: { ...state.syncStatus },
          ...(generated ? { recoverySecret: generated } : {}),
        };
      },
      async configure(config: SyncConfigPatch): Promise<SyncStatus> {
        if (config.endpointUrl !== undefined) {
          const ep = config.endpointUrl?.trim() ?? '';
          if (ep && !ep.toLowerCase().startsWith('https://')) {
            throw new Error('Sync endpoint URL must use https://');
          }
          state.syncStatus = { ...state.syncStatus, endpointUrl: ep || null };
        }
        if (config.bearerToken !== undefined) {
          state.syncStatus = {
            ...state.syncStatus,
            hasBearerToken: Boolean(config.bearerToken && config.bearerToken.trim().length > 0),
          };
        }
        if (config.collections) {
          state.syncStatus = {
            ...state.syncStatus,
            collections: { ...state.syncStatus.collections, ...config.collections },
          };
        }
        if (config.autoSyncEnabled !== undefined) {
          state.syncStatus = {
            ...state.syncStatus,
            autoSyncEnabled: Boolean(config.autoSyncEnabled),
          };
        }
        state.emitSyncStatus();
        return { ...state.syncStatus };
      },
      async exportBundle(filePath: string, passphrase?: string): Promise<SyncOperationResult> {
        if (!state.syncStatus.configured && (!passphrase || passphrase.length < 12)) {
          return {
            ok: false,
            revision: state.syncStatus.revision,
            mergedCounts: { bookmarks: 0, settings: 0, workspaces: 0, readingList: 0 },
            error: 'Configure a Sync Passphrase or provide an export passphrase',
            status: { ...state.syncStatus },
          };
        }
        state.syncStatus = {
          ...state.syncStatus,
          revision: state.syncStatus.revision + 1,
          lastSyncAt: Date.now(),
          lastError: null,
        };
        state.emitSyncStatus();
        return {
          ok: true,
          revision: state.syncStatus.revision,
          mergedCounts: {
            bookmarks: state.syncStatus.collections.bookmarks ? state.bookmarks.length : 0,
            settings: state.syncStatus.collections.settings ? 1 : 0,
            workspaces: state.syncStatus.collections.workspaces
              ? state.workspaces.filter((w) => !w.isPrivate).length
              : 0,
            readingList: state.syncStatus.collections.readingList ? state.readingList.length : 0,
          },
          filePath: filePath || 'aether-sync-backup.aethersync',
          status: { ...state.syncStatus },
        };
      },
      async importBundle(filePath: string, passphrase?: string): Promise<SyncOperationResult> {
        if (!state.syncStatus.configured && (!passphrase || passphrase.length < 12)) {
          return {
            ok: false,
            revision: state.syncStatus.revision,
            mergedCounts: { bookmarks: 0, settings: 0, workspaces: 0, readingList: 0 },
            error: 'Provide the bundle passphrase or configure sync first',
            status: { ...state.syncStatus },
          };
        }
        state.syncStatus = {
          ...state.syncStatus,
          revision: state.syncStatus.revision + 1,
          lastSyncAt: Date.now(),
          lastError: null,
        };
        state.emitSyncStatus();
        return {
          ok: true,
          revision: state.syncStatus.revision,
          mergedCounts: {
            bookmarks: state.bookmarks.length,
            settings: 1,
            workspaces: state.workspaces.filter((w) => !w.isPrivate).length,
            readingList: state.readingList.length,
          },
          filePath: filePath || 'aether-sync-backup.aethersync',
          status: { ...state.syncStatus },
        };
      },
      async runNow(): Promise<SyncOperationResult> {
        if (!state.syncStatus.configured || !state.syncStatus.endpointUrl) {
          return {
            ok: false,
            revision: state.syncStatus.revision,
            mergedCounts: { bookmarks: 0, settings: 0, workspaces: 0, readingList: 0 },
            error: 'Configure sync key and HTTPS endpoint first',
            status: { ...state.syncStatus },
          };
        }
        state.syncStatus = {
          ...state.syncStatus,
          revision: state.syncStatus.revision + 1,
          lastSyncAt: Date.now(),
          lastError: null,
        };
        state.emitSyncStatus();
        return {
          ok: true,
          revision: state.syncStatus.revision,
          mergedCounts: {
            bookmarks: state.bookmarks.length,
            settings: 1,
            workspaces: state.workspaces.filter((w) => !w.isPrivate).length,
            readingList: state.readingList.length,
          },
          status: { ...state.syncStatus },
        };
      },
      async disconnect(_wipeLocalState = false): Promise<SyncStatus> {
        state.syncStatus = {
          ...state.syncStatus,
          configured: false,
          namespaceId: null,
          revision: 0,
          endpointUrl: null,
          hasBearerToken: false,
          lastSyncAt: null,
          lastError: null,
          syncing: false,
        };
        state.emitSyncStatus();
        return { ...state.syncStatus };
      },
      async createPairing(opts?: {
        relayUrl?: string;
        allowLoopbackHttp?: boolean;
        ttlSecs?: number;
      }): Promise<SyncPairingResult> {
        const exp = Date.now() + (opts?.ttlSecs ? opts.ttlSecs * 1000 : 300_000);
        const hasRelay = Boolean(opts?.relayUrl);
        return {
          ok: true,
          code: 'AE7H9R',
          pairingCode: 'AE7H9R',
          ...(hasRelay
            ? {
                pairingSecret: 'preview-pairing-secret',
                roomToken: 'preview-room-token',
              }
            : {}),
          roomId: hasRelay ? 'preview-room-1' : null,
          relayUrl: opts?.relayUrl ?? null,
          expiresAt: exp,
          expiresAtMs: exp,
          mode: hasRelay ? 'relay-x25519-e2ee' : 'offline-code',
        };
      },
      async joinPairing(
        codeOrOpts:
          | string
          | {
              code: string;
              pairingSecret?: string;
              roomId?: string;
              roomToken?: string;
              relayUrl?: string;
              allowLoopbackHttp?: boolean;
            }
      ) {
        const rawCode = typeof codeOrOpts === 'string' ? codeOrOpts : codeOrOpts.code;
        const clean = rawCode.trim().toUpperCase().replace(/[^0-9A-Z]/g, '');
        if (clean.length !== 6) {
          return {
            ok: false,
            revision: state.syncStatus.revision,
            mergedCounts: { bookmarks: 0, settings: 0, workspaces: 0, readingList: 0 },
            error: 'Invalid 6-character pairing code',
            status: { ...state.syncStatus },
          };
        }
        const roomId = typeof codeOrOpts === 'string' ? null : (codeOrOpts.roomId ?? null);
        const relayUrl = typeof codeOrOpts === 'string' ? null : (codeOrOpts.relayUrl ?? null);
        const hasPairingSecret =
          typeof codeOrOpts !== 'string' && Boolean(codeOrOpts.pairingSecret?.trim());
        const mode = relayUrl
          ? hasPairingSecret
            ? 'relay-x25519-e2ee'
            : 'relay-code-room-e2ee'
          : 'offline-code';
        state.syncStatus = {
          ...state.syncStatus,
          configured: true,
          tier: state.syncStatus.tier ?? 'tier1-spake2',
          pairingRoomId: roomId,
          pairingMode: mode,
          relayUrl,
          revision: state.syncStatus.revision + 1,
          lastSyncAt: Date.now(),
        };
        state.emitSyncStatus();
        return {
          ok: true,
          revision: state.syncStatus.revision,
          mode,
          roomId,
          mergedCounts: {
            bookmarks: state.bookmarks.length,
            settings: 1,
            workspaces: 1,
            readingList: 0,
          },
          status: { ...state.syncStatus },
        };
      },
      async setTier(
        tier: SyncTier,
        config?: {
          byocProvider?: ByocProvider;
          byocPath?: string;
          endpointUrl?: string;
          relayUrl?: string | null;
          relayAllowLoopbackHttp?: boolean;
          webdavUrl?: string | null;
          webdavUsername?: string | null;
          webdavPassword?: string | null;
          webdavToken?: string | null;
        }
      ) {
        state.syncStatus = {
          ...state.syncStatus,
          tier,
          byocProvider: tier === 'tier2-byoc' ? (config?.byocProvider ?? 'onedrive') : null,
          ...(config?.byocPath !== undefined ? { byocPath: config.byocPath } : {}),
          ...(config?.endpointUrl !== undefined ? { endpointUrl: config.endpointUrl } : {}),
          ...(config?.relayUrl !== undefined ? { relayUrl: config.relayUrl } : {}),
          ...(config?.relayAllowLoopbackHttp !== undefined
            ? { relayAllowLoopbackHttp: config.relayAllowLoopbackHttp }
            : {}),
          ...(config?.webdavUrl !== undefined ? { webdavUrl: config.webdavUrl } : {}),
          ...(config?.webdavUsername !== undefined
            ? { webdavUsername: config.webdavUsername }
            : {}),
          ...(config?.webdavPassword !== undefined
            ? { hasWebdavPassword: Boolean(config.webdavPassword) }
            : {}),
          ...(config?.webdavToken !== undefined
            ? { hasWebdavToken: Boolean(config.webdavToken) }
            : {}),
        };
        state.emitSyncStatus();
        return { ...state.syncStatus };
      },
      async sendTab(payload: {
        url: string;
        title?: string;
        targetDeviceId?: string;
        targetWorkspaceId?: string;
      }) {
        if (!state.syncStatus.configured || !payload.url.trim()) {
          return { ok: false, error: 'Configure sync pairing first' };
        }
        return {
          ok: true,
          id: `tab-${Date.now()}`,
          seq: 1,
          namespaceId: state.syncStatus.namespaceId ?? 'preview-ns',
          createdAtMs: Date.now(),
        };
      },
      async pollSentTabs() {
        return { ok: true, headSeq: 0, lastSeq: 0, items: [] };
      },
      async byocPickFolder(initialDir?: string): Promise<FolderPickResult> {
        const chosen = initialDir?.trim() || 'C:\\Users\\Demo\\OneDrive\\Apps\\Aether';
        state.syncStatus = {
          ...state.syncStatus,
          tier: 'tier2-byoc',
          byocPath: chosen,
        };
        state.emitSyncStatus();
        return { canceled: false, path: chosen };
      },
      async byocSyncNow(folderPath?: string) {
        const resolved = folderPath?.trim() || (state.syncStatus.byocPath ?? '');
        if (!resolved) {
          return {
            ok: false,
            revision: state.syncStatus.revision,
            mergedCounts: { bookmarks: 0, settings: 0, workspaces: 0, readingList: 0 },
            error: 'No BYOC sync folder configured. Choose a folder first.',
            status: { ...state.syncStatus },
          };
        }
        if (!state.syncStatus.configured) {
          return {
            ok: false,
            revision: state.syncStatus.revision,
            mergedCounts: { bookmarks: 0, settings: 0, workspaces: 0, readingList: 0 },
            error: 'Configure a Sync Passphrase or Recovery Code first.',
            status: { ...state.syncStatus },
          };
        }
        state.syncStatus = {
          ...state.syncStatus,
          tier: 'tier2-byoc',
          revision: state.syncStatus.revision + 1,
          lastSyncAt: Date.now(),
          lastError: null,
        };
        state.emitSyncStatus();
        return {
          ok: true,
          revision: state.syncStatus.revision,
          mergedCounts: {
            bookmarks: state.bookmarks.length,
            settings: 0,
            workspaces: 0,
            readingList: 0,
          },
          filePath: resolved,
          deltasPulled: 0,
          deltaPushed: 'AetherSyncV2/deltas/preview-device-1/0001.delta.enc',
          checkpointApplied: null,
          status: { ...state.syncStatus },
        };
      },
    },
  };
}
