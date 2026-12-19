import type { AetherAPI } from '@shared/ipc';
import { INTERNAL_NEW_TAB_URL } from '@shared/constants';
import type {
  Bookmark,
  HistoryEntry,
  ImportOptions,
  ImportResult,
  OmniboxSuggestion,
  ReadingListItem,
  SessionSnapshot,
} from '@shared/types';
import { hasUnsafeUrlScheme, isSafeNavigationUrl } from '../../utils/format';
import { normalizeBoostConfig } from '../boostUtils';
import {
  BOOSTS_STORAGE_KEY,
  NOTES_KEY,
  READING_LIST_KEY,
  SESSIONS_STORAGE_KEY,
  rangeToMs,
  writeStorageJson,
} from '../nativeTransport';
import {
  logPreviewDebug,
  normalizeForgetfulDomain,
  type PreviewFallbackState,
} from './state';

export type PreviewDataDomain = Pick<
  AetherAPI,
  | 'omnibox'
  | 'bookmarks'
  | 'history'
  | 'downloads'
  | 'boosts'
  | 'readingList'
  | 'notes'
  | 'sessions'
  | 'importer'
>;

export function createDataDomain(state: PreviewFallbackState): PreviewDataDomain {
  return {
    omnibox: {
      async suggest(): Promise<OmniboxSuggestion[]> {
        return [];
      },
    },
    bookmarks: {
      async list() {
        return [...state.bookmarks];
      },
      async add(b) {
        if (hasUnsafeUrlScheme(b.url)) {
          throw new Error('Unsafe bookmark URL scheme');
        }
        const entry: Bookmark = { ...b, id: state.nextId('bm'), createdAt: Date.now() };
        state.bookmarks = [entry, ...state.bookmarks];
        return entry;
      },
      async remove(id: string) {
        state.bookmarks = state.bookmarks.filter((b) => b.id !== id);
        return true;
      },
      async update(id: string, patch) {
        if (patch.url !== undefined && hasUnsafeUrlScheme(patch.url)) {
          throw new Error('Unsafe bookmark URL scheme');
        }
        state.bookmarks = state.bookmarks.map((b) => (b.id === id ? { ...b, ...patch } : b));
        return state.bookmarks.find((b) => b.id === id) ?? null;
      },
      async reorder(orderedIds: string[]) {
        const byId = new Map(state.bookmarks.map((b) => [b.id, b]));
        const next: Bookmark[] = [];
        for (const id of orderedIds) {
          const item = byId.get(id);
          if (item) {
            next.push(item);
            byId.delete(id);
          }
        }
        for (const rest of byId.values()) next.push(rest);
        state.bookmarks = next;
        return [...state.bookmarks];
      },
      async renameFolder(oldName: string, newName: string) {
        const trimmed = newName.trim();
        if (!trimmed) return [...state.bookmarks];
        state.bookmarks = state.bookmarks.map((b) =>
          b.folder === oldName ? { ...b, folder: trimmed } : b
        );
        return [...state.bookmarks];
      },
      async deleteFolder(name: string) {
        state.bookmarks = state.bookmarks.filter((b) => b.folder !== name);
        return [...state.bookmarks];
      },
      async isBookmarked(url: string) {
        return state.bookmarks.some((b) => b.url === url);
      },
      async exportHtml() {
        const escapeHtml = (s: string) =>
          s
            .replace(/&/g, '&amp;')
            .replace(/</g, '&lt;')
            .replace(/>/g, '&gt;')
            .replace(/"/g, '&quot;')
            .replace(/'/g, '&#39;');
        return `<!DOCTYPE NETSCAPE-Bookmark-file-1><DL><p>${state.bookmarks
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
        const activeWs = state.workspaces.find((w) => w.id === state.activeWorkspaceId);
        if (activeWs?.isPrivate) return [];
        const isolatedIds = new Set(
          state.workspaces.filter((w) => w.strictIsolation || w.isPrivate).map((w) => w.id)
        );
        const targetWs = activeWs?.strictIsolation
          ? state.activeWorkspaceId
          : workspaceId && workspaceId !== 'all'
            ? isolatedIds.has(workspaceId) && workspaceId !== state.activeWorkspaceId
              ? null
              : workspaceId
            : null;
        const q = search?.trim().toLowerCase() ?? '';
        return state.history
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
        state.history = state.history.filter((h) => h.id !== id);
        return true;
      },
      async deleteDomain(domain: string, workspaceId?: string | null) {
        const target = normalizeForgetfulDomain(domain);
        if (!target) return 0;
        const isolatedIds = new Set(
          state.workspaces.filter((w) => w.strictIsolation || w.isPrivate).map((w) => w.id)
        );
        const targetWs = workspaceId && workspaceId !== 'all' ? workspaceId : null;
        const before = state.history.length;
        state.history = state.history.filter((h) => {
          if (normalizeForgetfulDomain(h.url) !== target) return true;
          const effWs = h.workspaceId ?? 'ws-default';
          if (targetWs) {
            return effWs !== targetWs;
          }
          return isolatedIds.has(effWs);
        });
        return before - state.history.length;
      },
      async deleteBatch(ids: string[]) {
        const idSet = new Set(ids);
        if (idSet.size === 0) return 0;
        const before = state.history.length;
        state.history = state.history.filter((h) => !idSet.has(h.id));
        return before - state.history.length;
      },
      async clear(range?: 'hour' | 'day' | 'week' | 'all', workspaceId?: string | null) {
        const ms = rangeToMs(range);
        const cutoff = ms !== null ? Date.now() - ms : null;
        state.history = state.history.filter((h) => {
          const matchesWs =
            !workspaceId || workspaceId === 'all' || (h.workspaceId ?? 'ws-default') === workspaceId;
          const matchesRange = cutoff === null || h.lastVisitedAt >= cutoff;
          return !(matchesWs && matchesRange);
        });
      },
    },
    downloads: {
      async list() {
        return [...state.downloads];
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
        const before = state.downloads.length;
        state.downloads = state.downloads.filter((d) => d.id !== id);
        const removed = state.downloads.length < before;
        if (removed) {
          state.listeners.downloads.forEach((cb) => cb([...state.downloads]));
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
        const next = state.downloads.filter(
          (d) => d.state === 'progressing' || d.state === 'paused'
        );
        if (next.length !== state.downloads.length) {
          state.downloads = next;
          state.listeners.downloads.forEach((cb) => cb([...state.downloads]));
        }
      },
    },
    boosts: {
      async list() {
        return { ...state.boostsMap };
      },
      async save(origin, config) {
        state.boostsMap = { ...state.boostsMap, [origin]: normalizeBoostConfig(origin, config) };
        writeStorageJson(BOOSTS_STORAGE_KEY, state.boostsMap);
      },
      async delete(origin) {
        const next = { ...state.boostsMap };
        delete next[origin];
        state.boostsMap = next;
        writeStorageJson(BOOSTS_STORAGE_KEY, state.boostsMap);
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
        return [...state.readingList];
      },
      async add(item) {
        if (hasUnsafeUrlScheme(item.url)) {
          throw new Error('Unsafe reading list URL scheme');
        }
        const created: ReadingListItem = {
          id: state.nextId('rl'),
          url: item.url,
          title: item.title || item.url,
          favicon: item.favicon,
          addedAt: Date.now(),
          isRead: false,
        };
        state.readingList = [created, ...state.readingList.filter((x) => x.url !== item.url)];
        writeStorageJson(READING_LIST_KEY, state.readingList);
        return created;
      },
      async toggleRead(id) {
        state.readingList = state.readingList.map((x) =>
          x.id === id ? { ...x, isRead: !x.isRead } : x
        );
        writeStorageJson(READING_LIST_KEY, state.readingList);
      },
      async delete(id) {
        state.readingList = state.readingList.filter((x) => x.id !== id);
        writeStorageJson(READING_LIST_KEY, state.readingList);
      },
    },
    notes: {
      async get() {
        return state.notesText;
      },
      async save(text) {
        state.notesText = text;
        try {
          if (typeof localStorage !== 'undefined') localStorage.setItem(NOTES_KEY, text);
        } catch (err) {
          logPreviewDebug('notes.save', err);
        }
      },
    },
    sessions: {
      async list() {
        return [...state.sessions];
      },
      async save(name, fallbackTabs) {
        const savedTabs = fallbackTabs
          ? fallbackTabs.map((t, idx) => ({
              id: state.nextId(`saved-${idx}`),
              url: t.url,
              title: t.title,
              favicon: '',
              isPinned: false,
              isMuted: false,
              groupId: null,
              workspaceId: state.activeWorkspaceId,
              zoomFactor: 1,
            }))
          : state.tabs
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
          id: state.nextId('sess'),
          name,
          createdAt: Date.now(),
          tabs: savedTabs,
        };
        state.sessions = [created, ...state.sessions];
        writeStorageJson(SESSIONS_STORAGE_KEY, state.sessions);
        return created;
      },
      async restore(id) {
        const found = state.sessions.find((s) => s.id === id);
        if (!found) return;
        for (const t of found.tabs) {
          const safeUrl = isSafeNavigationUrl(t.url) ? t.url : INTERNAL_NEW_TAB_URL;
          state.tabs = [
            ...state.tabs,
            {
              id: state.nextId('tab'),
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
              workspaceId: t.workspaceId || state.activeWorkspaceId,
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
        state.emitTabs();
      },
      async delete(id) {
        state.sessions = state.sessions.filter((s) => s.id !== id);
        writeStorageJson(SESSIONS_STORAGE_KEY, state.sessions);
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
          if (state.vaultUnlocked) {
            const now = Date.now();
            for (const row of rows) {
              const cols = row.split(',').map((c) => c.trim().replace(/^"|"$/g, ''));
              const [nameOrUrl = '', urlOrUser = '', userOrPass = '', maybePass = ''] = cols;
              const origin = urlOrUser.includes('://') ? urlOrUser : nameOrUrl;
              const username = urlOrUser.includes('://') ? userOrPass : urlOrUser;
              const password = urlOrUser.includes('://') ? maybePass : userOrPass;
              if (origin && password && !hasUnsafeUrlScheme(origin)) {
                state.vaultEntries = [
                  {
                    id: state.nextId('v'),
                    title: nameOrUrl || origin,
                    origin,
                    username,
                    password,
                    createdAt: now,
                    updatedAt: now,
                    passwordUpdatedAt: now,
                  },
                  ...state.vaultEntries,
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
              id: state.nextId('h'),
              url: 'https://news.ycombinator.com',
              title: 'Hacker News',
              visitCount: 4,
              lastVisitedAt: now - 3_600_000,
            },
            {
              id: state.nextId('h'),
              url: 'https://doc.rust-lang.org',
              title: 'Rust Documentation',
              visitCount: 7,
              lastVisitedAt: now - 7_200_000,
            },
            {
              id: state.nextId('h'),
              url: 'https://react.dev',
              title: 'React',
              visitCount: 3,
              lastVisitedAt: now - 10_800_000,
            },
          ];
          state.history = [...mockHistory, ...state.history];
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
  };
}
