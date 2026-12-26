import type { AetherAPI } from '@shared/ipc';
import { INTERNAL_NEW_TAB_URL, isDefaultOAuthBypassUrl } from '@shared/constants';
import type {
  SpaceRouteTestResult,
  SpaceRoutingRule,
  SplitLayoutPreset,
  SplitPaneSlot,
  Tab,
  TabGroup,
  TabGroupColor,
  ThemeMode,
  Workspace,
} from '@shared/types';
import {
  clamp,
  previewTitleForUrl,
  resolveNavigationTarget,
  type PreviewFallbackState,
} from './state';

export type PreviewWorkspacesDomain = Required<
  Pick<AetherAPI, 'groups' | 'workspaces' | 'splitView' | 'glance' | 'sidebar' | 'media'>
>;

export function createWorkspacesDomain(state: PreviewFallbackState): PreviewWorkspacesDomain {
  const promoteToTab = async (): Promise<Tab | null> => {
    if (!state.glanceState.open || !state.glanceState.url) return null;
    const targetUrl = state.glanceState.url;
    const wsId = state.glanceState.workspaceId ?? state.activeWorkspaceId;
    const ws = state.workspaces.find((w) => w.id === wsId);
    const created: Tab = {
      id: state.nextId('tab'),
      url: targetUrl,
      title: state.glanceState.title ?? previewTitleForUrl(targetUrl),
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
    state.tabs = [...state.tabs, created];
    state.activeTabId = created.id;
    state.glanceState = {
      open: false,
      url: null,
      title: null,
      sourceTabId: null,
      loading: false,
    };
    state.emitGlance();
    state.emitTabs();
    return created;
  };

  const glanceApi: NonNullable<AetherAPI['glance']> = {
    async open(url: string, sourceTabId?: string | null) {
      state.glanceState = {
        open: true,
        url: resolveNavigationTarget(url, state.settings),
        title: previewTitleForUrl(url),
        sourceTabId: sourceTabId ?? state.activeTabId,
        workspaceId: state.activeWorkspaceId,
        loading: false,
      };
      state.emitGlance();
      return { ...state.glanceState };
    },
    async close() {
      state.glanceState = {
        open: false,
        url: null,
        title: null,
        sourceTabId: null,
        workspaceId: null,
        loading: false,
      };
      state.emitGlance();
      return { ...state.glanceState };
    },
    promoteToTab,
    async promoteToSplit() {
      const sourceId = state.glanceState.sourceTabId ?? state.activeTabId;
      const promoted = await promoteToTab();
      if (promoted) {
        state.splitView = {
          ...state.splitView,
          enabled: true,
          leftTabId: sourceId ?? promoted.id,
          rightTabId: promoted.id,
          activePane: 'right',
          ratio: 0.5,
          layout: 'cols-2',
        };
        state.emitSplit();
      }
      return { ...state.splitView };
    },
  };

  const mediaApi: AetherAPI['media'] = {
    async list() {
      return state.tabs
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
      const exists = state.tabs.some((t) => t.id === tabId);
      if (!exists) return { ok: false };
      if (action === 'mute' || action === 'unmute') {
        state.tabs = state.tabs.map((t) =>
          t.id === tabId ? { ...t, isMuted: action === 'mute' } : t
        );
        state.emitTabs();
      } else if (action === 'play') {
        state.tabs = state.tabs.map((t) =>
          t.id === tabId ? { ...t, mediaPaused: false, isAudible: true } : t
        );
        state.emitTabs();
      } else if (action === 'pause') {
        state.tabs = state.tabs.map((t) =>
          t.id === tabId ? { ...t, mediaPaused: true, isAudible: false } : t
        );
        state.emitTabs();
      } else if (action === 'toggle') {
        state.tabs = state.tabs.map((t) => {
          if (t.id !== tabId) return t;
          const nextPaused = !t.mediaPaused;
          return { ...t, mediaPaused: nextPaused, isAudible: !nextPaused };
        });
        state.emitTabs();
      }
      return { ok: true };
    },
    async redockPip(tabId) {
      await mediaApi.control(tabId, 'pip');
      const target = state.tabs.find((t) => t.id === tabId);
      if (target) {
        if (target.workspaceId && target.workspaceId !== state.activeWorkspaceId) {
          state.activeWorkspaceId = target.workspaceId;
          state.emitWorkspaces();
        }
        state.activeTabId = target.id;
        state.emitTabs();
      }
      return {
        ok: Boolean(target),
        tabId,
        workspaceId: target?.workspaceId,
      };
    },
  };

  return {
    groups: {
      async create(name: string, color: TabGroupColor, workspaceId?: string) {
        const g: TabGroup = {
          id: state.nextId('grp'),
          name,
          color,
          collapsed: false,
          workspaceId: workspaceId ?? state.activeWorkspaceId,
        };
        state.tabGroups = [...state.tabGroups, g];
        state.emitGroups();
        return g;
      },
      async update(groupId: string, patch) {
        state.tabGroups = state.tabGroups.map((g) => (g.id === groupId ? { ...g, ...patch } : g));
        state.emitGroups();
        return state.tabGroups.find((g) => g.id === groupId) ?? null;
      },
      async delete(groupId: string) {
        state.tabGroups = state.tabGroups.filter((g) => g.id !== groupId);
        state.tabs = state.tabs.map((t) => (t.groupId === groupId ? { ...t, groupId: null } : t));
        state.emitGroups();
        state.emitTabs();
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
        const id = state.nextId('ws');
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
          routeMode: 'direct',
          lockedByBiometric: false,
          biometricAutoLockMinutes: 0,
          biometricLockOnBlur: false,
          externalAgentPolicy: isPrivate ? 'blocked' : 'read-only',
          routingRules: [],
        };
        state.workspaces = [...state.workspaces, ws];
        state.emitWorkspaces();
        return ws;
      },
      async switch(workspaceId: string, targetTabId?: string) {
        if (!state.workspaces.some((w) => w.id === workspaceId)) return;
        state.activeWorkspaceId = workspaceId;
        const wsTabs = state.tabs.filter((t) => t.workspaceId === workspaceId);
        let targetTab = targetTabId ? wsTabs.find((t) => t.id === targetTabId) : undefined;
        if (!targetTab) {
          targetTab =
            wsTabs.length > 0
              ? wsTabs.reduce((best, cur) => (cur.lastActiveAt >= best.lastActiveAt ? cur : best))
              : undefined;
        }
        if (!targetTab) {
          const ws = state.workspaces.find((w) => w.id === workspaceId);
          targetTab = {
            id: state.nextId('tab'),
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
          state.tabs = [...state.tabs, targetTab];
        }
        state.activeTabId = targetTab.id;
        state.emitTabs();
        state.emitWorkspaces();
      },
      async update(workspaceId: string, patch) {
        state.workspaces = state.workspaces.map((w) => {
          if (w.id !== workspaceId) return w;
          const next: Workspace = { ...w, ...patch };
          if (patch.themeOverride === '') delete next.themeOverride;
          if (patch.accentOverride === '') delete next.accentOverride;
          return next;
        });
        state.emitWorkspaces();
        return state.workspaces.find((w) => w.id === workspaceId) ?? null;
      },
      async delete(workspaceId: string) {
        if (state.workspaces.length <= 1) return;
        state.workspaceLanes.delete(workspaceId.trim().toLowerCase());
        state.workspaces = state.workspaces.filter((w) => w.id !== workspaceId);
        state.tabs = state.tabs.filter((t) => t.workspaceId !== workspaceId);
        if (state.activeWorkspaceId === workspaceId) {
          state.activeWorkspaceId = state.workspaces[0]?.id ?? 'ws-default';
          state.activeTabId =
            state.tabs.find((t) => t.workspaceId === state.activeWorkspaceId)?.id ?? null;
        }
        state.emitWorkspaces();
        state.emitTabs();
      },
      async setRoutingRules(workspaceId: string, rules: SpaceRoutingRule[]) {
        state.workspaces = state.workspaces.map((w) =>
          w.id === workspaceId ? { ...w, routingRules: [...rules] } : w
        );
        state.emitWorkspaces();
        return state.workspaces.find((w) => w.id === workspaceId) ?? null;
      },
      async testRoute(
        url: string,
        currentWorkspaceId = state.activeWorkspaceId,
        openerTabId?: string | null
      ): Promise<SpaceRouteTestResult> {
        const allRules = state.workspaces
          .flatMap((w) => w.routingRules ?? [])
          .filter((r) => r.enabled);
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
        state.workspaces = state.workspaces.map((w) =>
          w.id === workspaceId ? { ...w, lockedByBiometric: true } : w
        );
        state.emitWorkspaces();
        return { ok: true, locked: true };
      },
      async unlock(workspaceId: string, masterPassword?: string) {
        const target = state.workspaces.find((w) => w.id === workspaceId);
        if (!target) {
          return { ok: false, locked: true, outcome: 'not-found' };
        }
        if (masterPassword !== undefined && masterPassword.length > 0) {
          if (!state.vaultInitialized || !state.vaultMasterPassword) {
            return { ok: false, locked: true, outcome: 'vault-password-unavailable' };
          }
          if (masterPassword !== state.vaultMasterPassword) {
            return { ok: false, locked: true, outcome: 'invalid-password' };
          }
          state.workspaces = state.workspaces.map((w) =>
            w.id === workspaceId ? { ...w, lockedByBiometric: false } : w
          );
          state.emitWorkspaces();
          return { ok: true, locked: false, outcome: 'vault-password-fallback' };
        }
        if (state.vaultInitialized && state.vaultMasterPassword) {
          return { ok: false, locked: true, outcome: 'unavailable' };
        }
        if (state.vaultHelloEnabled) {
          state.workspaces = state.workspaces.map((w) =>
            w.id === workspaceId ? { ...w, lockedByBiometric: false } : w
          );
          state.emitWorkspaces();
          return { ok: true, locked: false, outcome: 'verified' };
        }
        return { ok: false, locked: true, outcome: 'unavailable' };
      },
    },
    splitView: {
      async enable(leftTabId?: string, rightTabId?: string) {
        const left = leftTabId ?? state.activeTabId;
        const right = rightTabId ?? state.tabs.find((t) => t.id !== left)?.id ?? left;
        state.splitView = {
          ...state.splitView,
          enabled: true,
          leftTabId: left,
          rightTabId: right,
          activePane: 'left',
          ratio: 0.5,
          layout: state.splitView.layout ?? 'cols-2',
          panes: [
            { tabId: left, workspaceId: state.tabs.find((t) => t.id === left)?.workspaceId ?? null },
            {
              tabId: right,
              workspaceId: state.tabs.find((t) => t.id === right)?.workspaceId ?? null,
            },
          ],
          activePaneIndex: 0,
        };
        state.emitSplit();
        return state.splitView;
      },
      async disable() {
        state.splitView = {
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
        state.emitSplit();
        return state.splitView;
      },
      async setRatio(ratio: number) {
        state.splitView = { ...state.splitView, ratio: Math.max(0.2, Math.min(0.8, ratio)) };
        state.emitSplit();
        return state.splitView;
      },
      async swap() {
        state.splitView = {
          ...state.splitView,
          leftTabId: state.splitView.rightTabId,
          rightTabId: state.splitView.leftTabId,
        };
        state.emitSplit();
        return state.splitView;
      },
      async setActivePane(pane: 'left' | 'right' | number) {
        const nextIndex =
          typeof pane === 'number' && Number.isFinite(pane)
            ? Math.max(0, Math.min(3, Math.floor(pane)))
            : pane === 'right'
              ? 1
              : 0;
        const nextSide: 'left' | 'right' = nextIndex === 1 ? 'right' : 'left';
        state.splitView = {
          ...state.splitView,
          activePane: nextSide,
          activePaneIndex: nextIndex,
        };
        state.emitSplit();
        return state.splitView;
      },
      async setLayout(layout: SplitLayoutPreset) {
        state.splitView = { ...state.splitView, enabled: true, layout };
        state.emitSplit();
        return state.splitView;
      },
      async setPanes(panes: SplitPaneSlot[]) {
        state.splitView = {
          ...state.splitView,
          enabled: panes.length >= 2,
          panes: [...panes],
          leftTabId: panes[0]?.tabId ?? state.splitView.leftTabId,
          rightTabId: panes[1]?.tabId ?? state.splitView.rightTabId,
        };
        state.emitSplit();
        return state.splitView;
      },
      async setRatios(ratios: { ratio?: number; secondaryRatio?: number; crossRatio?: number }) {
        state.splitView = {
          ...state.splitView,
          ...(ratios.ratio !== undefined ? { ratio: clamp(ratios.ratio, 0.2, 0.8) } : {}),
          ...(ratios.secondaryRatio !== undefined
            ? { secondaryRatio: clamp(ratios.secondaryRatio, 0.2, 0.8) }
            : {}),
          ...(ratios.crossRatio !== undefined
            ? { crossRatio: clamp(ratios.crossRatio, 0.2, 0.8) }
            : {}),
        };
        state.emitSplit();
        return state.splitView;
      },
    },
    glance: glanceApi,
    sidebar: {
      async getState() {
        return { ...state.sidebarAppState };
      },
      async openApp(payload: { appId: string; url: string; width?: number }) {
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
        state.sidebarAppState = {
          open: true,
          appId,
          url: parsed.toString(),
          width:
            payload.width !== undefined
              ? Math.round(clamp(payload.width, 260, 640))
              : state.sidebarAppState.width,
        };
        state.emitSidebar();
        return { ...state.sidebarAppState };
      },
      async closeApp() {
        state.sidebarAppState = { ...state.sidebarAppState, open: false };
        state.emitSidebar();
        return { ...state.sidebarAppState };
      },
      async resize(width: number) {
        state.sidebarAppState = {
          ...state.sidebarAppState,
          width: Math.round(clamp(width, 260, 640)),
        };
        state.emitSidebar();
        return { ...state.sidebarAppState };
      },
      async navigate(url: string) {
        let parsed: URL;
        try {
          parsed = new URL(url.trim());
        } catch {
          throw new Error('Invalid sidebar URL');
        }
        if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
          throw new Error('Sidebar apps only allow http:// or https:// URLs');
        }
        state.sidebarAppState = {
          ...state.sidebarAppState,
          url: parsed.toString(),
        };
        state.emitSidebar();
        return { ...state.sidebarAppState };
      },
    },
    media: mediaApi,
  };
}
