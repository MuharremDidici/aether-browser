import type { AetherAPI, CreateTabOptions } from '@shared/ipc';
import { INTERNAL_NEW_TAB_URL } from '@shared/constants';
import type {
  ClosedTabEntry,
  ScreenshotClip,
  ScreenshotMode,
  Tab,
  TabFolder,
  TabPinTier,
  TranslateRenderMode,
  TranslateTextOptions,
} from '@shared/types';
import { stripTrackingParamsLocal } from '../nativeTransport';
import {
  previewTitleForUrl,
  resolveNavigationTarget,
  type PreviewFallbackState,
} from './state';

export type PreviewTabsDomain = Required<
  Pick<AetherAPI, 'window' | 'tabs' | 'folders' | 'zoom' | 'screenshot'>
>;

export function createTabsDomain(state: PreviewFallbackState): PreviewTabsDomain {
  const tabsApi: AetherAPI['tabs'] = {
    async create(options?: CreateTabOptions) {
      const wsId = options?.workspaceId ?? state.activeWorkspaceId;
      const ws = state.workspaces.find((w) => w.id === wsId);
      const rawUrl = options?.url ?? INTERNAL_NEW_TAB_URL;
      const targetUrl = rawUrl.startsWith('aether://')
        ? rawUrl
        : resolveNavigationTarget(rawUrl, state.settings);
      const title = previewTitleForUrl(targetUrl);
      const isPrivate = options?.isPrivate ?? ws?.isPrivate ?? false;
      const tab: Tab = {
        id: state.nextId('tab'),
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
      state.tabs = [...state.tabs, tab];
      if (options?.activate !== false) state.activeTabId = tab.id;
      state.recordPreviewHistory(targetUrl, title, wsId, isPrivate);
      state.emitTabs();
      return tab;
    },
    async close(tabId: string) {
      const idx = state.tabs.findIndex((t) => t.id === tabId);
      const target = idx !== -1 ? state.tabs[idx] : undefined;
      if (target && !target.isPrivate) {
        state.closedTabs = [
          {
            url: target.url,
            title: target.title,
            favicon: target.favicon,
            workspaceId: target.workspaceId,
            groupId: target.groupId,
            isPinned: target.isPinned,
            closedAt: Date.now(),
          },
          ...state.closedTabs,
        ].slice(0, 30);
      }
      state.tabs = state.tabs.filter((t) => t.id !== tabId);
      if (state.activeTabId === tabId) {
        const wsId = target?.workspaceId ?? state.activeWorkspaceId;
        const sameWs = state.tabs.filter((t) => t.workspaceId === wsId);
        if (sameWs.length > 0) {
          const sameWsIdx = Math.min(idx, sameWs.length - 1);
          state.activeTabId = sameWs[Math.max(0, sameWsIdx)]?.id ?? sameWs[0]?.id ?? null;
        } else {
          state.activeTabId =
            state.tabs.find((t) => t.workspaceId === state.activeWorkspaceId)?.id ?? null;
        }
      }
      state.emitTabs();
    },
    async closeToRight(tabId: string) {
      const idx = state.tabs.findIndex((t) => t.id === tabId);
      const anchorTab = idx !== -1 ? state.tabs[idx] : undefined;
      if (!anchorTab) return 0;
      const targetWorkspaceId = anchorTab.workspaceId;
      const toCloseIds = new Set<string>();
      const newlyClosed: ClosedTabEntry[] = [];

      for (let i = idx + 1; i < state.tabs.length; i++) {
        const candidate = state.tabs[i];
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
        state.closedTabs = [...newlyClosed.reverse(), ...state.closedTabs].slice(0, 30);
      }
      state.tabs = state.tabs.filter((t) => !toCloseIds.has(t.id));
      if (state.activeTabId && toCloseIds.has(state.activeTabId)) {
        state.activeTabId = tabId;
      }
      state.emitTabs();
      return toCloseIds.size;
    },
    async closeMany(tabIds: string[]) {
      const idSet = new Set(tabIds);
      const closed = state.tabs.filter((t) => idSet.has(t.id) && !t.isPinned);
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
        state.closedTabs = [...newlyClosed.reverse(), ...state.closedTabs].slice(0, 30);
      }
      const closedSet = new Set(closed.map((t) => t.id));
      state.tabs = state.tabs.filter((t) => !closedSet.has(t.id));
      if (state.activeTabId && closedSet.has(state.activeTabId)) {
        state.activeTabId =
          state.tabs.find((t) => t.workspaceId === state.activeWorkspaceId)?.id ??
          state.tabs[0]?.id ??
          null;
      }
      state.emitTabs();
      return closed.length;
    },
    async activate(tabId: string) {
      let targetWs: string | null = null;
      state.tabs = state.tabs.map((t) => {
        if (t.id === tabId) {
          targetWs = t.workspaceId;
          return { ...t, isHibernated: false, lastActiveAt: Date.now() };
        }
        return t;
      });
      state.activeTabId = tabId;
      if (targetWs && targetWs !== state.activeWorkspaceId) {
        state.activeWorkspaceId = targetWs;
        state.emitWorkspaces();
      }
      state.emitTabs();
    },
    async reopenClosed() {
      const entry = state.closedTabs.shift();
      if (!entry) return null;
      const tab: Tab = {
        id: state.nextId('tab'),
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
      state.tabs = [...state.tabs, tab];
      state.activeTabId = tab.id;
      state.emitTabs();
      return tab;
    },
    async getClosed() {
      return [...state.closedTabs];
    },
    async duplicate(tabId: string) {
      const src = state.tabs.find((t) => t.id === tabId);
      if (!src) return null;
      const copy: Tab = { ...src, id: state.nextId('tab'), lastActiveAt: Date.now() };
      state.tabs = [...state.tabs, copy];
      state.activeTabId = copy.id;
      state.emitTabs();
      return copy;
    },
    async togglePin(tabId: string) {
      state.tabs = state.tabs.map((t) => (t.id === tabId ? { ...t, isPinned: !t.isPinned } : t));
      state.emitTabs();
      return state.tabs.find((t) => t.id === tabId) ?? null;
    },
    async toggleMute(tabId: string) {
      state.tabs = state.tabs.map((t) => (t.id === tabId ? { ...t, isMuted: !t.isMuted } : t));
      state.emitTabs();
      return state.tabs.find((t) => t.id === tabId) ?? null;
    },
    async reorder(tabId: string, toIndexOrId: number | string, placeAfter = false) {
      const fromIdx = state.tabs.findIndex((t) => t.id === tabId);
      const fromTab = fromIdx !== -1 ? state.tabs[fromIdx] : undefined;
      if (!fromTab) return;
      const fromPinned = fromTab.isPinned;
      if (typeof toIndexOrId === 'string') {
        if (toIndexOrId === tabId) return;
        const rawToIdx = state.tabs.findIndex((t) => t.id === toIndexOrId);
        const targetTab = rawToIdx !== -1 ? state.tabs[rawToIdx] : undefined;
        if (!targetTab || targetTab.isPinned !== fromPinned) return;
        const next = [...state.tabs];
        const [item] = next.splice(fromIdx, 1);
        if (!item) return;
        const adjToIdx = fromIdx < rawToIdx ? rawToIdx - 1 : rawToIdx;
        const insertAt = placeAfter ? adjToIdx + 1 : adjToIdx;
        next.splice(Math.min(insertAt, next.length), 0, item);
        state.tabs = next;
        state.emitTabs();
        return;
      }
      if (toIndexOrId < 0 || toIndexOrId >= state.tabs.length) return;
      const next = [...state.tabs];
      const [item] = next.splice(fromIdx, 1);
      if (!item) return;
      next.splice(toIndexOrId, 0, item);
      state.tabs = next;
      state.emitTabs();
    },
    async detachToWindow(tabId: string) {
      if (state.tabs.length <= 1) return { ok: false };
      const idx = state.tabs.findIndex((t) => t.id === tabId);
      const removed = idx !== -1 ? state.tabs[idx] : undefined;
      if (!removed) return { ok: false };
      state.tabs = state.tabs.filter((t) => t.id !== tabId);
      if (state.activeTabId === tabId) {
        const sameWs = state.tabs.filter((t) => t.workspaceId === removed.workspaceId);
        state.activeTabId =
          sameWs[Math.min(idx, Math.max(0, sameWs.length - 1))]?.id ?? state.tabs[0]?.id ?? null;
      }
      state.emitTabs();
      return { ok: true };
    },
    async dragHover(_active: boolean) {},
    async navigate(tabId: string, input: string) {
      const url = resolveNavigationTarget(input, state.settings);
      const title = previewTitleForUrl(url);
      const targetTab = state.tabs.find((t) => t.id === tabId);
      state.tabs = state.tabs.map((t) => (t.id === tabId ? { ...t, url, title } : t));
      if (targetTab) {
        state.recordPreviewHistory(url, title, targetTab.workspaceId, targetTab.isPrivate);
      }
      state.emitTabs();
    },
    async goBack() {},
    async goForward() {},
    async getNavHistory(_tabId: string, _dir: 'back' | 'forward') {
      return state.history.slice(0, 10);
    },
    async reload() {},
    async stop() {},
    async setZoom(tabId: string, factor: number) {
      state.tabs = state.tabs.map((t) => (t.id === tabId ? { ...t, zoomFactor: factor } : t));
      state.emitTabs();
      return factor;
    },
    async setScrollY(tabId: string, scrollY: number) {
      const exists = state.tabs.some((t) => t.id === tabId);
      if (!exists) return false;
      state.tabs = state.tabs.map((t) => (t.id === tabId ? { ...t, scrollY } : t));
      return true;
    },
    async hibernate(tabId: string) {
      state.tabs = state.tabs.map((t) =>
        t.id === tabId ? { ...t, isHibernated: true, memoryKB: 2, cpuPercent: 0 } : t
      );
      state.emitTabs();
      return true;
    },
    async wake(tabId: string) {
      state.tabs = state.tabs.map((t) =>
        t.id === tabId ? { ...t, isHibernated: false, memoryKB: 24000 } : t
      );
      state.emitTabs();
      return true;
    },
    async hibernateInactive() {
      let count = 0;
      state.tabs = state.tabs.map((t) => {
        if (t.id !== state.activeTabId && !t.isPinned && !t.isHibernated) {
          count++;
          return { ...t, isHibernated: true, memoryKB: 2, cpuPercent: 0 };
        }
        return t;
      });
      state.emitTabs();
      return count;
    },
    async findInPage() {},
    async stopFind() {},
    async toggleDevTools() {},
    async captureScreenshot(tabId: string, mode: ScreenshotMode = 'visible', clip?: ScreenshotClip) {
      if (!state.tabs.some((t) => t.id === tabId)) return null;
      return state.buildPreviewScreenshot(mode, clip);
    },
    async print() {},
    async printToPdf() {
      return { ok: false, path: null };
    },
    async getReaderContent(tabId: string) {
      const t = state.tabs.find((x) => x.id === tabId);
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
      state.tabs = state.tabs.map((t) => (t.id === tabId ? { ...t, groupId } : t));
      state.emitTabs();
    },
    async moveToWorkspace(tabId: string, workspaceId: string) {
      state.tabs = state.tabs.map((t) => (t.id === tabId ? { ...t, workspaceId } : t));
      state.emitTabs();
    },
    async togglePip() {
      return { ok: false };
    },
    async translate(_tabId: string, _targetLang: string) {},
    async translateInPlace() {
      return {
        ok: false,
        status: 'error' as const,
        count: 0,
        errorCode: 'preview-unavailable' as const,
      };
    },
    async translateRestore() {
      return { ok: true };
    },
    async translateCancel() {
      return { ok: true, cancelled: false };
    },
    async translateSetMode(_tabId: string, mode: TranslateRenderMode) {
      return {
        ok: false,
        mode,
        errorCode: 'preview-unavailable' as const,
      };
    },
    async translateText(text: string, targetLang: string, options?: TranslateTextOptions) {
      return {
        ok: true,
        translatedText: text,
        targetLang,
        detectedSourceLang: options?.sourceLang && options.sourceLang !== 'auto'
          ? options.sourceLang
          : undefined,
        provider: 'preview',
        cached: false,
      };
    },
    async contextAction(_tabId: string, action: string, payload?: string) {
      if (
        action === 'copy-text' &&
        payload &&
        typeof navigator !== 'undefined' &&
        navigator.clipboard?.writeText
      ) {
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
      const t = state.tabs.find((x) => x.id === tabId);
      if (!t || !/^https?:\/\//i.test(t.url)) return;
      await tabsApi.create({
        url: `view-source:${t.url}`,
        workspaceId: t.workspaceId,
        activate: true,
      });
    },
    async archiveToday(olderThanHours = state.settings.todayAutoArchiveHours ?? 24) {
      const cutoffMs = Date.now() - Math.max(1, olderThanHours) * 3_600_000;
      const toArchive = state.tabs.filter(
        (t) =>
          !t.isPinned &&
          (!t.pinTier || t.pinTier === 'none') &&
          t.id !== state.activeTabId &&
          (t.lastTouchedAt ?? t.lastActiveAt) <= cutoffMs
      );
      if (toArchive.length === 0) return 0;
      const archiveIds = new Set(toArchive.map((t) => t.id));
      state.closedTabs = [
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
        ...state.closedTabs,
      ].slice(0, 50);
      state.tabs = state.tabs.filter((t) => !archiveIds.has(t.id));
      state.emitTabs();
      return toArchive.length;
    },
    async setPinTier(tabId: string, pinTier: TabPinTier, essentialContainerId?: string) {
      state.tabs = state.tabs.map((t) =>
        t.id === tabId
          ? {
              ...t,
              pinTier,
              isPinned: pinTier !== 'none',
              ...(essentialContainerId !== undefined ? { essentialContainerId } : {}),
            }
          : t
      );
      state.emitTabs();
      return state.tabs.find((t) => t.id === tabId) ?? null;
    },
    async setFolder(tabId: string, folderId: string | null) {
      const normalized = folderId && folderId.trim() ? folderId.trim() : null;
      state.tabs = state.tabs.map((t) => (t.id === tabId ? { ...t, folderId: normalized } : t));
      state.emitTabs();
      return state.tabs.find((t) => t.id === tabId) ?? null;
    },
  };

  return {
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
        state.windowState = { ...state.windowState, isMaximized: !state.windowState.isMaximized };
        state.listeners.window.forEach((cb) => cb({ ...state.windowState }));
        return state.windowState;
      },
      async close() {},
      async toggleFullScreen() {
        state.windowState = { ...state.windowState, isFullScreen: !state.windowState.isFullScreen };
        state.listeners.window.forEach((cb) => cb({ ...state.windowState }));
        return state.windowState;
      },
      async setInsets() {},
      async setOverlayVisible() {},
      async setOverlayCutouts(_rects, _interactive, _preserveChromeFocus) {},
    },
    tabs: tabsApi,
    folders: {
      async upsert(folder: TabFolder) {
        const exists = state.tabFolders.some((f) => f.id === folder.id);
        state.tabFolders = exists
          ? state.tabFolders.map((f) => (f.id === folder.id ? { ...folder } : f))
          : [...state.tabFolders, { ...folder }];
        state.emitFolders();
        return [...state.tabFolders];
      },
      async delete(folderId: string) {
        state.tabFolders = state.tabFolders.filter(
          (f) => f.id !== folderId && f.parentFolderId !== folderId
        );
        state.tabs = state.tabs.map((t) => (t.folderId === folderId ? { ...t, folderId: null } : t));
        state.emitFolders();
        state.emitTabs();
        return [...state.tabFolders];
      },
      async refreshLive(_folderId?: string) {
        state.emitFolders();
        return [...state.tabFolders];
      },
    },
    zoom: {
      async get(origin: string) {
        return state.zoomByOrigin.get(origin) ?? 1.0;
      },
      async set(origin: string, factor: number) {
        const clamped = Math.max(0.25, Math.min(3.0, Number(factor) || 1.0));
        state.zoomByOrigin.set(origin, clamped);
        return clamped;
      },
    },
    screenshot: {
      async capture(mode: ScreenshotMode, clip?: ScreenshotClip) {
        return state.buildPreviewScreenshot(mode, clip);
      },
    },
  };
}
