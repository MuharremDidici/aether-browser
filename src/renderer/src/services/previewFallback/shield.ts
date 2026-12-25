import type { AetherAPI } from '@shared/ipc';
import type { FilterListsStatus } from '@shared/types';
import type {
  ClearBrowsingDataOptions,
  ForgetfulDomainToggleResult,
  PermissionDecision,
  PermissionPromptResponsePayload,
  PermissionType,
  ShieldConfig,
  SiteSecurityInfo,
  SiteShieldOverride,
} from '@shared/security-types';
import { rangeToMs } from '../nativeTransport';
import {
  logPreviewDebug,
  normalizeForgetfulDomain,
  type PreviewFallbackState,
} from './state';

export type PreviewShieldDomain = Pick<AetherAPI, 'security'>;

export function createShieldDomain(state: PreviewFallbackState): PreviewShieldDomain {
  return {
    security: {
      async getShieldConfig() {
        return { ...state.shieldConfig };
      },
      async updateShieldConfig(patch: Partial<ShieldConfig>) {
        const nextProvider = patch.dohProvider ?? state.shieldConfig.dohProvider;
        const nextCustomUrl = (patch.dohCustomUrl ?? state.shieldConfig.dohCustomUrl ?? '').trim();
        if (nextProvider === 'custom' && nextCustomUrl && !/^https:\/\/.+/i.test(nextCustomUrl)) {
          throw new Error('Custom DoH URL must start with https://');
        }
        state.shieldConfig = { ...state.shieldConfig, ...patch };
        state.settings = { ...state.settings, shield: state.shieldConfig };
        if (
          patch.dohProvider !== undefined ||
          patch.dohCustomUrl !== undefined ||
          patch.dohEnabled !== undefined
        ) {
          state.tunnelStatus = {
            ...state.tunnelStatus,
            dohProvider: state.shieldConfig.dohProvider || 'cloudflare',
            dohCustomUrl: state.shieldConfig.dohCustomUrl || '',
            dohEnabled: Boolean(state.shieldConfig.dohEnabled),
          };
          state.emitTunnelStatus();
        }
        state.emitSettings();
        return { ...state.shieldConfig };
      },
      async setSiteOverride(host: string, override: Partial<SiteShieldOverride> | null) {
        const nextOverrides = { ...state.shieldConfig.siteOverrides };
        if (!override) {
          delete nextOverrides[host];
        } else {
          nextOverrides[host] = {
            host,
            enabled: override.enabled ?? true,
            blockAds: override.blockAds ?? state.shieldConfig.blockAds,
            blockTrackers: override.blockTrackers ?? state.shieldConfig.blockTrackers,
            blockScripts: override.blockScripts ?? false,
            antiFingerprint: override.antiFingerprint ?? state.shieldConfig.antiFingerprint,
            blockThirdPartyCookies:
              override.blockThirdPartyCookies ?? state.shieldConfig.blockThirdPartyCookies,
            httpsOnly: override.httpsOnly ?? state.shieldConfig.httpsOnly,
          };
        }
        state.shieldConfig = { ...state.shieldConfig, siteOverrides: nextOverrides };
        state.settings = { ...state.settings, shield: state.shieldConfig };
        state.emitSettings();
        return { ...state.shieldConfig };
      },
      async toggleWhitelist(origin: string) {
        const exists = state.shieldConfig.customWhitelist.includes(origin);
        state.shieldConfig = {
          ...state.shieldConfig,
          customWhitelist: exists
            ? state.shieldConfig.customWhitelist.filter((o) => o !== origin)
            : [...state.shieldConfig.customWhitelist, origin],
        };
        state.settings = { ...state.settings, shield: state.shieldConfig };
        state.emitSettings();
        return !exists;
      },
      async toggleForgetfulDomain(domain: string): Promise<ForgetfulDomainToggleResult> {
        const normalized = normalizeForgetfulDomain(domain);
        const current = state.shieldConfig.forgetfulDomains ?? [];
        if (!normalized) {
          return { domain: '', enabled: false, forgetfulDomains: [...current] };
        }
        const exists = current.includes(normalized);
        const next = exists
          ? current.filter((d) => d !== normalized)
          : [...current, normalized];
        state.shieldConfig = { ...state.shieldConfig, forgetfulDomains: next };
        state.settings = { ...state.settings, shield: state.shieldConfig };
        state.emitSettings();
        return { domain: normalized, enabled: !exists, forgetfulDomains: [...next] };
      },
      async getShieldStats() {
        return { ...state.shieldStats };
      },
      async resetShieldStats() {
        state.shieldStats = {
          ...state.shieldStats,
          totalBlocked: 0,
          adBlockCount: 0,
          trackerBlockCount: 0,
          cryptominerBlockCount: 0,
          malwareBlockCount: 0,
          popupsBlocked: 0,
          cookieBannersBlocked: 0,
        };
      },
      async getBounceStatus() {
        return {
          pendingCount: 0,
          totalFlagged: 0,
          totalPurged: 0,
          recentFlagged: [],
          protectedOrigins: [],
          windowMs: 600_000,
        };
      },
      async purgeBounceTrackers() {
        return {
          purged: [],
          count: 0,
          status: {
            pendingCount: 0,
            totalFlagged: 0,
            totalPurged: 0,
            recentFlagged: [],
            protectedOrigins: [],
            windowMs: 600_000,
          },
        };
      },
      async addBounceProtectedOrigin(origin: string) {
        return {
          pendingCount: 0,
          totalFlagged: 0,
          totalPurged: 0,
          recentFlagged: [],
          protectedOrigins: origin.trim() ? [origin.trim().toLowerCase()] : [],
          windowMs: 600_000,
        };
      },
      async removeBounceProtectedOrigin() {
        return {
          removed: false,
          status: {
            pendingCount: 0,
            totalFlagged: 0,
            totalPurged: 0,
            recentFlagged: [],
            protectedOrigins: [],
            windowMs: 600_000,
          },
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
          } catch (err) {
            logPreviewDebug('security.getSiteInfo', err);
          }
        }
        return {
          url,
          origin,
          state: isInternal ? 'internal' : isHttps ? 'secure' : 'insecure',
          isHttps,
          isWhitelisted: state.shieldConfig.customWhitelist.includes(origin),
          blockedOnPage: 0,
          permissions: state.permissions.filter((p) => p.origin === origin),
          mixedContent: false,
        };
      },
      async getPermissions(origin?: string) {
        return origin
          ? state.permissions.filter((p) => p.origin === origin)
          : [...state.permissions];
      },
      async setPermission(
        origin: string,
        permission: PermissionType,
        decision: PermissionDecision
      ) {
        state.permissions = [
          ...state.permissions.filter((p) => !(p.origin === origin && p.permission === permission)),
          { origin, permission, decision, updatedAt: Date.now() },
        ];
      },
      async respondPermissionPrompt(payload: PermissionPromptResponsePayload) {
        if (payload.remember) {
          state.permissions = [
            ...state.permissions.filter(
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
        state.permissions = origin ? state.permissions.filter((p) => p.origin !== origin) : [];
      },
      async allowCertBypass(_originUrl: string) {
        return { ok: true };
      },
      async clearBrowsingData(options: ClearBrowsingDataOptions) {
        const ms = options.rangeMs !== undefined ? options.rangeMs : rangeToMs(options.range);
        const cutoff = ms !== null ? Date.now() - ms : null;
        if (options.history) {
          state.history =
            cutoff === null ? [] : state.history.filter((h) => h.lastVisitedAt < cutoff);
        }
        if (options.downloads) {
          state.downloads =
            cutoff === null ? [] : state.downloads.filter((d) => d.startedAt < cutoff);
        }
        if (options.cookies) {
          state.permissions =
            cutoff === null ? [] : state.permissions.filter((p) => p.updatedAt < cutoff);
        }
        if (options.cache) {
          state.zoomByOrigin.clear();
        }
        if (options.localStorage || options.storage) {
          state.boostsMap = {};
          state.readingList = [];
          state.notesText = '';
          state.sessions = [];
        }
        if (options.closedTabs) state.closedTabs = [];
      },
      async clearSiteData(_origin: string) {
        // Preview fallback no-op
      },
      async panicBurn() {
        state.history = [];
        state.closedTabs = [];
        state.tabs = state.tabs.filter((t) => !t.isPrivate);
        state.emitTabs();
        return { ok: true };
      },
      async getAudit() {
        return {
          cspEnforced: true,
          sandboxEnabled: true,
          contextIsolation: true,
          nodeIntegrationDisabled: true,
          httpsOnly: state.shieldConfig.httpsOnly,
          antiFingerprint: state.shieldConfig.antiFingerprint,
          shieldEnabled: state.shieldConfig.enabled,
          smartscreenEnabled: Boolean(state.shieldConfig.smartscreenEnabled),
          strictTrackingPrevention: Boolean(state.shieldConfig.strictTrackingPrevention),
          strictOriginIsolation: Boolean(state.shieldConfig.strictOriginIsolation),
          ed25519KeyConfigured: false,
          authenticodeSigned: false,
          helloHardwareBacked: false,
          vaultStatus: {
            ...state.getVaultStatusSnapshot(),
            failedAttempts: 0,
            lockedUntil: null,
          },
        };
      },
      async getFilterLists(): Promise<FilterListsStatus> {
        return {
          totalRules: state.filterListsState.totalRules,
          lists: state.filterListsState.lists.map((l) => ({ ...l })),
        };
      },
      async updateFilterLists() {
        const now = Date.now();
        state.filterListsState = {
          totalRules: state.filterListsState.lists
            .filter((l) => l.enabled !== false)
            .reduce((sum, l) => sum + l.ruleCount, 0),
          lists: state.filterListsState.lists.map((l) => ({ ...l, updatedAt: now })),
        };
        return {
          ok: true,
          totalRules: state.filterListsState.totalRules,
          lists: state.filterListsState.lists.map((l) => ({ ...l })),
        };
      },
      async setFilterListEnabled(id: string, enabled: boolean) {
        const nextLists = state.filterListsState.lists.map((l) =>
          l.id === id ? { ...l, enabled } : l
        );
        const totalRules = nextLists
          .filter((l) => l.enabled !== false)
          .reduce((sum, l) => sum + l.ruleCount, 0);
        state.filterListsState = { totalRules, lists: nextLists };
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
        if (!state.filterListsState.lists.some((l) => l.id === id)) {
          state.filterListsState.lists.push({
            id,
            name: `Custom: ${host}`,
            ruleCount: 0,
            updatedAt: Date.now(),
            enabled: true,
          });
        }
        state.shieldConfig = {
          ...state.shieldConfig,
          customFilterUrls: Array.from(
            new Set([...(state.shieldConfig.customFilterUrls ?? []), clean])
          ),
        };
        return {
          ok: true,
          id,
          totalRules: state.filterListsState.totalRules,
          lists: state.filterListsState.lists.map((l) => ({ ...l })),
        };
      },
      async removeCustomFilterUrl(url: string) {
        const clean = url.trim();
        let host = 'custom';
        try {
          host = new URL(clean).hostname || 'custom';
        } catch (err) {
          logPreviewDebug('security.removeCustomFilterUrl', err);
        }
        const id = `custom-${host}`;
        const nextLists = state.filterListsState.lists.filter((l) => l.id !== id);
        const totalRules = nextLists
          .filter((l) => l.enabled !== false)
          .reduce((sum, l) => sum + l.ruleCount, 0);
        state.filterListsState = { totalRules, lists: nextLists };
        state.shieldConfig = {
          ...state.shieldConfig,
          customFilterUrls: (state.shieldConfig.customFilterUrls ?? []).filter((u) => u !== clean),
        };
        return {
          ok: true,
          totalRules: state.filterListsState.totalRules,
          lists: state.filterListsState.lists.map((l) => ({ ...l })),
        };
      },
    },
  };
}
