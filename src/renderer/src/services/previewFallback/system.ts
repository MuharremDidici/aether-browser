import type { AetherAPI } from '@shared/ipc';
import { APP_VERSION, ECO_MODE_PRESETS } from '@shared/constants';
import type {
  AetherModManifest,
  AppInstallStatus,
  AppUpdateState,
  BrowserProfile,
  BrowserSettings,
  BrowserSnapshot,
  EcoMode,
  EcoPolicy,
  ExtensionInstallResult,
  ExtensionsManifest,
  InstalledExtension,
  ProfileSwitchResult,
  ProfilesManifest,
  PwaManifestSummary,
  ResourceLimiterConfig,
} from '@shared/types';
import type { FolderPickResult } from '@shared/security-types';
import { clamp, sanitizeTunnelConfig, type PreviewFallbackState } from './state';

export type PreviewSystemDomain = Pick<
  AetherAPI,
  | 'app'
  | 'shell'
  | 'dialog'
  | 'settings'
  | 'performance'
  | 'extensions'
  | 'profiles'
  | 'updater'
  | 'shortcuts'
  | 'pwa'
  | 'mods'
  | 'on'
>;

export function createSystemDomain(state: PreviewFallbackState): PreviewSystemDomain {
  const noopUnsub = () => () => {};

  const inspectManifest = async (url: string): Promise<PwaManifestSummary | null> => {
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
        workspaceId: state.activeWorkspaceId,
      };
    } catch {
      return null;
    }
  };

  const pwaApi: AetherAPI['pwa'] = {
    async list(): Promise<PwaManifestSummary[]> {
      return [...state.installedPwas];
    },
    inspectManifest,
    async installApp(
      manifestUrlOrSummary: string | PwaManifestSummary,
      workspaceId = state.activeWorkspaceId
    ): Promise<PwaManifestSummary> {
      let app: PwaManifestSummary;
      if (typeof manifestUrlOrSummary !== 'string') {
        app = {
          ...manifestUrlOrSummary,
          workspaceId,
          installedAt: Date.now(),
        };
      } else {
        const inspected = await inspectManifest(manifestUrlOrSummary);
        if (!inspected) {
          throw new Error('Invalid PWA manifest URL');
        }
        app = { ...inspected, workspaceId, installedAt: Date.now() };
      }
      state.installedPwas = [...state.installedPwas.filter((a) => a.appId !== app.appId), app];
      state.emitPwaApps();
      return app;
    },
    async launchApp(_appId: string): Promise<{ ok: boolean }> {
      return { ok: true };
    },
    async removeApp(appId: string): Promise<{ ok: boolean }> {
      state.installedPwas = state.installedPwas.filter((a) => a.appId !== appId);
      state.emitPwaApps();
      return { ok: true };
    },
  };

  return {
    app: {
      async getSnapshot(): Promise<BrowserSnapshot> {
        return {
          tabs: [...state.tabs],
          activeTabId: state.activeTabId,
          tabGroups: [...state.tabGroups],
          workspaces: [...state.workspaces],
          activeWorkspaceId: state.activeWorkspaceId,
          splitView: { ...state.splitView },
          settings: { ...state.settings },
          windowState: { ...state.windowState },
          shieldStats: { ...state.shieldStats },
          bootstrap: {
            bookmarks: [...state.bookmarks],
            downloads: [...state.downloads],
            boosts: { ...state.boostsMap },
            updater: {
              status: 'idle',
              currentVersion: APP_VERSION,
              downloadedBytes: 0,
              totalBytes: 0,
              percent: 0,
              sha256Verified: false,
            },
            tunnel: { ...state.tunnelStatus },
            extensions: { extensions: state.extensionsList.map((e) => ({ ...e })) },
            profiles: {
              activeProfileId: state.profilesManifest.activeProfileId,
              profiles: state.profilesManifest.profiles.map((p) => ({ ...p })),
            },
            sidebar: { ...state.sidebarAppState },
            vaultStatus: state.getVaultStatusSnapshot(),
            installedPwas: [...state.installedPwas],
            tabFolders: [...state.tabFolders],
          },
          tabFolders: [...state.tabFolders],
          glance: { ...state.glanceState },
          lockedWorkspaceIds: state.workspaces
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
        return { ...state.settings };
      },
      async update(patch: Partial<BrowserSettings>) {
        state.settings = {
          ...state.settings,
          ...patch,
          ntpWidgets: patch.ntpWidgets
            ? { ...state.settings.ntpWidgets, ...patch.ntpWidgets }
            : state.settings.ntpWidgets,
          resourceLimiter: patch.resourceLimiter
            ? { ...state.settings.resourceLimiter, ...patch.resourceLimiter }
            : state.settings.resourceLimiter,
          eco: patch.eco ? { ...state.settings.eco, ...patch.eco } : state.settings.eco,
          shield: patch.shield ? { ...state.settings.shield, ...patch.shield } : state.settings.shield,
          tunnel: patch.tunnel
            ? sanitizeTunnelConfig({ ...state.tunnelConfig, ...patch.tunnel })
            : state.settings.tunnel,
        };
        if (patch.shield) {
          state.shieldConfig = state.settings.shield;
          if (patch.shield.dohProvider) {
            state.tunnelStatus = { ...state.tunnelStatus, dohProvider: patch.shield.dohProvider };
            state.emitTunnelStatus();
          }
        }
        if (patch.tunnel && state.settings.tunnel) {
          state.tunnelConfig = state.settings.tunnel;
          if (patch.tunnel.mode !== undefined) {
            state.applyTunnelModeState(state.tunnelConfig.mode);
          }
        }
        state.emitSettings();
        return { ...state.settings };
      },
    },
    performance: {
      async getMetrics() {
        return state.getMetrics();
      },
      async setEcoMode(mode: EcoMode) {
        const policy: EcoPolicy = { ...ECO_MODE_PRESETS[mode] };
        state.settings = { ...state.settings, eco: policy };
        state.emitSettings();
        return policy;
      },
      async updateEcoPolicy(patch: Partial<EcoPolicy>) {
        state.settings = { ...state.settings, eco: { ...state.settings.eco, ...patch } };
        state.emitSettings();
        return state.settings.eco;
      },
      async updateLimiter(patch: Partial<ResourceLimiterConfig>) {
        const merged: ResourceLimiterConfig = { ...state.settings.resourceLimiter, ...patch };
        state.settings = {
          ...state.settings,
          resourceLimiter: {
            ...merged,
            cpuLimitPercent: Math.round(clamp(merged.cpuLimitPercent, 10, 100)),
            ramLimitMb: Math.round(clamp(merged.ramLimitMb, 256, 16384)),
            networkDownloadKbps: Math.max(0, Math.round(merged.networkDownloadKbps)),
            networkUploadKbps: Math.max(0, Math.round(merged.networkUploadKbps)),
          },
        };
        state.emitSettings();
        return state.settings.resourceLimiter;
      },
      async trimMemory() {
        return { ok: true, freedMB: 42 };
      },
      async killTab(tabId: string) {
        const idx = state.tabs.findIndex((t) => t.id === tabId);
        const target = idx !== -1 ? state.tabs[idx] : undefined;
        if (!target) return false;
        state.tabs = state.tabs.filter((t) => t.id !== tabId);
        if (state.activeTabId === tabId) {
          const sameWs = state.tabs.filter((t) => t.workspaceId === target.workspaceId);
          if (sameWs.length > 0) {
            const sameWsIdx = Math.min(idx, sameWs.length - 1);
            state.activeTabId = sameWs[Math.max(0, sameWsIdx)]?.id ?? sameWs[0]?.id ?? null;
          } else {
            state.activeTabId =
              state.tabs.find((t) => t.workspaceId === state.activeWorkspaceId)?.id ?? null;
          }
        }
        state.emitTabs();
        return true;
      },
      async setTelemetryActive(active: boolean) {
        state.telemetryActive = Boolean(active);
        void state.telemetryActive;
        return true;
      },
    },
    extensions: {
      async list(): Promise<ExtensionsManifest> {
        return { extensions: state.extensionsList.map((e) => ({ ...e })) };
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
        state.extensionsList = [...state.extensionsList.filter((e) => e.id !== ext.id), ext];
        const manifest = { extensions: state.extensionsList.map((e) => ({ ...e })) };
        state.emitExtensions();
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
        state.extensionsList = [...state.extensionsList.filter((e) => e.id !== ext.id), ext];
        const manifest = { extensions: state.extensionsList.map((e) => ({ ...e })) };
        state.emitExtensions();
        return { canceled: false, extension: ext, manifest };
      },
      async toggle(id: string, enabled: boolean): Promise<ExtensionsManifest> {
        if (!state.extensionsList.some((e) => e.id === id)) {
          throw new Error(`Extension not found: ${id}`);
        }
        state.extensionsList = state.extensionsList.map((e) =>
          e.id === id ? { ...e, enabled } : e
        );
        state.emitExtensions();
        return { extensions: state.extensionsList.map((e) => ({ ...e })) };
      },
      async remove(id: string): Promise<ExtensionsManifest> {
        if (!state.extensionsList.some((e) => e.id === id)) {
          throw new Error(`Extension not found: ${id}`);
        }
        state.extensionsList = state.extensionsList.filter((e) => e.id !== id);
        state.emitExtensions();
        return { extensions: state.extensionsList.map((e) => ({ ...e })) };
      },
      async pin(id: string, pinned: boolean): Promise<ExtensionsManifest> {
        state.extensionsList = state.extensionsList.map((e) =>
          e.id === id ? { ...e, pinnedToToolbar: pinned } : e
        );
        state.emitExtensions();
        return { extensions: state.extensionsList.map((e) => ({ ...e })) };
      },
    },
    profiles: {
      async list(): Promise<ProfilesManifest> {
        return {
          activeProfileId: state.profilesManifest.activeProfileId,
          profiles: state.profilesManifest.profiles.map((p) => ({ ...p })),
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
        const slug =
          name
            .toLowerCase()
            .replace(/[^a-z0-9-_]+/g, '-')
            .replace(/^-+|-+$/g, '') || 'profile';
        let id = slug === 'default' ? 'profile' : slug;
        if (state.profilesManifest.profiles.some((p) => p.id === id)) {
          id = `${id}-${state.profilesManifest.profiles.length + 1}`;
        }
        const created: BrowserProfile = {
          id,
          name: name.slice(0, 64),
          avatarColor: raw.avatarColor || '#6366f1',
          avatarEmoji: raw.avatarEmoji || '🌐',
          createdAt: now,
          lastUsedAt: now,
        };
        state.profilesManifest = {
          ...state.profilesManifest,
          profiles: [...state.profilesManifest.profiles, created],
        };
        state.emitProfiles();
        return { ...created };
      },
      async update(patch: {
        id: string;
        name?: string;
        avatarColor?: string;
        avatarEmoji?: string;
      }): Promise<BrowserProfile> {
        const existing = state.profilesManifest.profiles.find((p) => p.id === patch.id);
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
        state.profilesManifest = {
          ...state.profilesManifest,
          profiles: state.profilesManifest.profiles.map((p) => (p.id === patch.id ? updated : p)),
        };
        state.emitProfiles();
        return { ...updated };
      },
      async delete(id: string): Promise<ProfilesManifest> {
        const cleanId = id.trim();
        if (!cleanId) throw new Error('Missing profile id');
        if (cleanId.toLowerCase() === 'default') {
          throw new Error('Cannot delete the default profile');
        }
        if (!state.profilesManifest.profiles.some((p) => p.id === cleanId)) {
          throw new Error(`Cannot remove profile: ${cleanId}`);
        }
        const remaining = state.profilesManifest.profiles.filter((p) => p.id !== cleanId);
        state.profilesManifest = {
          activeProfileId:
            state.profilesManifest.activeProfileId === cleanId
              ? (remaining[0]?.id ?? 'default')
              : state.profilesManifest.activeProfileId,
          profiles: remaining,
        };
        state.emitProfiles();
        return {
          activeProfileId: state.profilesManifest.activeProfileId,
          profiles: state.profilesManifest.profiles.map((p) => ({ ...p })),
        };
      },
      async switch(id: string): Promise<ProfileSwitchResult> {
        const target = state.profilesManifest.profiles.find((p) => p.id === id);
        if (!target) {
          throw new Error(`Profile not found: ${id}`);
        }
        const now = Date.now();
        state.profilesManifest = {
          activeProfileId: id,
          profiles: state.profilesManifest.profiles.map((p) =>
            p.id === id ? { ...p, lastUsedAt: now } : p
          ),
        };
        state.emitProfiles();
        return {
          ok: true,
          profileId: id,
          pid: 9999,
          manifest: {
            activeProfileId: state.profilesManifest.activeProfileId,
            profiles: state.profilesManifest.profiles.map((p) => ({ ...p })),
          },
        };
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
    shortcuts: {
      async setRecording(_recording: boolean) {
        // Preview fallback no-op
      },
    },
    pwa: pwaApi,
    mods: {
      async list() {
        return [...state.modsList];
      },
      async save(mod: AetherModManifest) {
        const exists = state.modsList.some((m) => m.id === mod.id);
        state.modsList = exists
          ? state.modsList.map((m) => (m.id === mod.id ? { ...mod } : m))
          : [...state.modsList, { ...mod }];
        state.settings = { ...state.settings, aetherMods: [...state.modsList] };
        state.emitMods();
        state.emitSettings();
        return [...state.modsList];
      },
      async toggle(id: string, enabled: boolean) {
        state.modsList = state.modsList.map((m) => (m.id === id ? { ...m, enabled } : m));
        state.settings = { ...state.settings, aetherMods: [...state.modsList] };
        state.emitMods();
        state.emitSettings();
        return [...state.modsList];
      },
      async remove(id: string) {
        state.modsList = state.modsList.filter((m) => m.id !== id);
        state.settings = { ...state.settings, aetherMods: [...state.modsList] };
        state.emitMods();
        state.emitSettings();
        return [...state.modsList];
      },
    },
    on: {
      tabsUpdated(cb) {
        state.listeners.tabs.add(cb);
        return () => state.listeners.tabs.delete(cb);
      },
      tabPatch: noopUnsub,
      groupsUpdated(cb) {
        state.listeners.groups.add(cb);
        return () => state.listeners.groups.delete(cb);
      },
      workspacesUpdated(cb) {
        state.listeners.workspaces.add(cb);
        return () => state.listeners.workspaces.delete(cb);
      },
      splitViewUpdated(cb) {
        state.listeners.split.add(cb);
        return () => state.listeners.split.delete(cb);
      },
      windowStateUpdated(cb) {
        state.listeners.window.add(cb);
        return () => state.listeners.window.delete(cb);
      },
      maxButtonHover: noopUnsub,
      settingsUpdated(cb) {
        state.listeners.settings.add(cb);
        return () => state.listeners.settings.delete(cb);
      },
      metricsUpdated(cb) {
        state.listeners.metrics.add(cb);
        return () => state.listeners.metrics.delete(cb);
      },
      tabMetricsUpdated(cb) {
        state.listeners.tabMetrics.add(cb);
        return () => state.listeners.tabMetrics.delete(cb);
      },
      downloadsUpdated(cb) {
        state.listeners.downloads.add(cb);
        return () => state.listeners.downloads.delete(cb);
      },
      shieldStatsUpdated(cb) {
        state.listeners.shieldStats.add(cb);
        return () => state.listeners.shieldStats.delete(cb);
      },
      shieldBlockedRequest: noopUnsub,
      findInPageResult: noopUnsub,
      shortcutTriggered: noopUnsub,
      openCommandPalette(cb) {
        state.listeners.openCommandPalette.add(cb);
        return () => state.listeners.openCommandPalette.delete(cb);
      },
      zapperSelected(cb) {
        state.listeners.zapperSelected.add(cb);
        return () => state.listeners.zapperSelected.delete(cb);
      },
      statusBarText: noopUnsub,
      dismissOverlays: noopUnsub,
      translateState: noopUnsub,
      vaultStatus(cb) {
        state.listeners.vaultStatus.add(cb);
        return () => state.listeners.vaultStatus.delete(cb);
      },
      vaultPasswordPrompt: noopUnsub,
      vaultAutofillState: noopUnsub,
      vaultCardsUpdated(cb) {
        state.listeners.vaultCards.add(cb);
        return () => state.listeners.vaultCards.delete(cb);
      },
      vaultAddressesUpdated(cb) {
        state.listeners.vaultAddresses.add(cb);
        return () => state.listeners.vaultAddresses.delete(cb);
      },
      inlineAutofillRequested(cb) {
        state.listeners.inlineAutofill.add(cb);
        return () => state.listeners.inlineAutofill.delete(cb);
      },
      extensionsUpdated(cb) {
        state.listeners.extensions.add(cb);
        return () => state.listeners.extensions.delete(cb);
      },
      profilesUpdated(cb) {
        state.listeners.profiles.add(cb);
        return () => state.listeners.profiles.delete(cb);
      },
      sidebarUpdated(cb) {
        state.listeners.sidebar.add(cb);
        return () => state.listeners.sidebar.delete(cb);
      },
      permissionPrompt: noopUnsub,
      appUpdateState: noopUnsub,
      tunnelStatusChanged(cb) {
        state.listeners.tunnelStatus.add(cb);
        return () => state.listeners.tunnelStatus.delete(cb);
      },
      tabDropPreview: noopUnsub,
      tabUnresponsive: noopUnsub,
      aiStreamChunk(cb) {
        state.listeners.aiStreamChunk.add(cb);
        return () => state.listeners.aiStreamChunk.delete(cb);
      },
      aiStreamDone(cb) {
        state.listeners.aiStreamDone.add(cb);
        return () => state.listeners.aiStreamDone.delete(cb);
      },
      aiInlineAction(cb) {
        state.listeners.aiInlineAction.add(cb);
        return () => state.listeners.aiInlineAction.delete(cb);
      },
      syncStatusUpdated(cb) {
        state.listeners.syncStatus.add(cb);
        return () => state.listeners.syncStatus.delete(cb);
      },
      glanceUpdated(cb) {
        state.listeners.glance.add(cb);
        return () => state.listeners.glance.delete(cb);
      },
      foldersUpdated(cb) {
        state.listeners.folders.add(cb);
        return () => state.listeners.folders.delete(cb);
      },
      modsUpdated(cb) {
        state.listeners.mods.add(cb);
        return () => state.listeners.mods.delete(cb);
      },
      pilotCheckpoint(cb) {
        state.listeners.pilotCheckpoint.add(cb);
        return () => state.listeners.pilotCheckpoint.delete(cb);
      },
      pilotStatusUpdated(cb) {
        state.listeners.pilotStatus.add(cb);
        return () => state.listeners.pilotStatus.delete(cb);
      },
      pilotStepUpdated(cb) {
        state.listeners.pilotStepUpdated.add(cb);
        return () => state.listeners.pilotStepUpdated.delete(cb);
      },
      pilotTaskEvent(cb) {
        state.listeners.pilotTaskEvent.add(cb);
        return () => state.listeners.pilotTaskEvent.delete(cb);
      },
      voiceTranscript(cb) {
        state.listeners.voiceTranscript.add(cb);
        return () => state.listeners.voiceTranscript.delete(cb);
      },
      workUpdated(cb) {
        state.listeners.workUpdated.add(cb);
        return () => state.listeners.workUpdated.delete(cb);
      },
      pwaAppsUpdated(cb) {
        state.listeners.pwaApps.add(cb);
        return () => state.listeners.pwaApps.delete(cb);
      },
      spaceRouted(cb) {
        state.listeners.spaceRouted.add(cb);
        return () => state.listeners.spaceRouted.delete(cb);
      },
      spaceRoutePrompt(cb) {
        state.listeners.spaceRoutePrompt.add(cb);
        return () => state.listeners.spaceRoutePrompt.delete(cb);
      },
      chromeThemeChanged(cb) {
        state.listeners.chromeThemeChanged.add(cb);
        return () => state.listeners.chromeThemeChanged.delete(cb);
      },
      fullscreenChanged(cb) {
        state.listeners.fullscreenChanged.add(cb);
        return () => state.listeners.fullscreenChanged.delete(cb);
      },
    },
  };
}
