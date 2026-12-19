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
            revision: state.syncStatus.revision,
            mergedCounts: { bookmarks: 0, settings: 0, workspaces: 0, readingList: 0 },
            error: 'Invalid 6-character pairing code',
            status: { ...state.syncStatus },
          };
        }
        state.syncStatus = {
          ...state.syncStatus,
          configured: true,
          tier: state.syncStatus.tier ?? 'tier1-spake2',
          revision: state.syncStatus.revision + 1,
          lastSyncAt: Date.now(),
        };
        state.emitSyncStatus();
        return {
          ok: true,
          revision: state.syncStatus.revision,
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
        config?: { byocProvider?: ByocProvider; byocPath?: string; endpointUrl?: string }
      ) {
        state.syncStatus = {
          ...state.syncStatus,
          tier,
          byocProvider: tier === 'tier2-byoc' ? (config?.byocProvider ?? 'onedrive') : null,
          ...(config?.byocPath !== undefined ? { byocPath: config.byocPath } : {}),
          ...(config?.endpointUrl !== undefined ? { endpointUrl: config.endpointUrl } : {}),
        };
        state.emitSyncStatus();
        return { ...state.syncStatus };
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
