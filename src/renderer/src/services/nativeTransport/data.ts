import { IPC_INVOKE, type AetherAPI } from '@shared/ipc';
import { asOptionalNumber, isRecord, isString } from '@shared/ipcValidation';
import type {
  Bookmark,
  DetectedBrowser,
  DownloadItem,
  HistoryEntry,
  ImportOptions,
  ImportResult,
  MediaSessionInfo,
  OmniboxSuggestion,
  ReadingListItem,
  SessionSnapshot,
  SiteBoostConfig,
} from '@shared/types';
import { normalizeBoostConfig } from '../boostUtils';
import {
  BOOSTS_STORAGE_KEY,
  READING_LIST_KEY,
  SESSIONS_STORAGE_KEY,
  logTransportDebug,
  normalizeOkResult,
  readStorageJson,
  writeStorageJson,
  type NativeInvokeFn,
} from './core';

export type NativeDataDomain = Pick<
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
  | 'media'
>;

export function createNativeDataDomain(invoke: NativeInvokeFn): NativeDataDomain {
  return {
    omnibox: {
      suggest: (query: string) => invoke<OmniboxSuggestion[]>(IPC_INVOKE.OMNIBOX_SUGGEST, query),
    },
    bookmarks: {
      list: () => invoke<Bookmark[]>(IPC_INVOKE.BOOKMARKS_LIST),
      add: (bookmark: Omit<Bookmark, 'id' | 'createdAt'>) =>
        invoke<Bookmark>(IPC_INVOKE.BOOKMARKS_ADD, bookmark),
      remove: (id: string) => invoke<boolean>(IPC_INVOKE.BOOKMARKS_REMOVE, id),
      update: (id: string, patch: Partial<Pick<Bookmark, 'title' | 'url' | 'folder'>>) =>
        invoke<Bookmark | null>(IPC_INVOKE.BOOKMARKS_UPDATE, id, patch),
      reorder: (orderedIds: string[]) =>
        invoke<Bookmark[]>(IPC_INVOKE.BOOKMARKS_REORDER, orderedIds),
      renameFolder: (oldName: string, newName: string) =>
        invoke<Bookmark[]>(IPC_INVOKE.BOOKMARKS_RENAME_FOLDER, { oldName, newName }),
      deleteFolder: (name: string) =>
        invoke<Bookmark[]>(IPC_INVOKE.BOOKMARKS_DELETE_FOLDER, { name }),
      isBookmarked: (url: string) => invoke<boolean>(IPC_INVOKE.BOOKMARKS_IS_BOOKMARKED, url),
      exportHtml: () => invoke<string>(IPC_INVOKE.BOOKMARKS_EXPORT_HTML),
      importHtml: (html: string) => invoke<number>(IPC_INVOKE.BOOKMARKS_IMPORT_HTML, html),
    },
    history: {
      query: (search?: string, limit?: number, workspaceId?: string | null) =>
        invoke<HistoryEntry[]>(IPC_INVOKE.HISTORY_QUERY, search, limit, workspaceId ?? undefined),
      delete: (id: string) => invoke<boolean>(IPC_INVOKE.HISTORY_DELETE, id),
      deleteDomain: (domain: string, workspaceId?: string | null) =>
        workspaceId === undefined
          ? invoke<number>(IPC_INVOKE.HISTORY_DELETE_DOMAIN, domain)
          : invoke<number>(IPC_INVOKE.HISTORY_DELETE_DOMAIN, domain, workspaceId ?? null),
      deleteBatch: (ids: string[]) => invoke<number>(IPC_INVOKE.HISTORY_DELETE_BATCH, ids),
      clear: (range?: 'hour' | 'day' | 'week' | 'all', workspaceId?: string | null) =>
        invoke<void>(IPC_INVOKE.HISTORY_CLEAR, range, workspaceId ?? undefined),
    },
    downloads: {
      list: () => invoke<DownloadItem[]>(IPC_INVOKE.DOWNLOADS_LIST),
      pause: (id: string) => invoke<boolean>(IPC_INVOKE.DOWNLOADS_PAUSE, id),
      resume: (id: string) => invoke<boolean>(IPC_INVOKE.DOWNLOADS_RESUME, id),
      cancel: (id: string) => invoke<boolean>(IPC_INVOKE.DOWNLOADS_CANCEL, id),
      delete: (id: string) => invoke<boolean>(IPC_INVOKE.DOWNLOADS_DELETE, id),
      open: (id: string, confirmDangerous?: boolean) =>
        confirmDangerous !== undefined
          ? invoke<boolean>(IPC_INVOKE.DOWNLOADS_OPEN, id, confirmDangerous)
          : invoke<boolean>(IPC_INVOKE.DOWNLOADS_OPEN, id),
      showInFolder: (id: string) => invoke<boolean>(IPC_INVOKE.DOWNLOADS_SHOW_IN_FOLDER, id),
      clearCompleted: () => invoke<void>(IPC_INVOKE.DOWNLOADS_CLEAR_COMPLETED),
    },
    boosts: {
      list: async () => {
        try {
          const raw = await invoke<Record<string, Partial<SiteBoostConfig>>>(
            IPC_INVOKE.BOOSTS_LIST
          );
          if (isRecord(raw)) {
            const out: Record<string, SiteBoostConfig> = {};
            for (const [origin, cfg] of Object.entries(raw)) {
              out[origin] = normalizeBoostConfig(origin, cfg);
            }
            return out;
          }
        } catch (err) {
          console.warn('[aetherClient] boosts.list failed, falling back to local cache:', err);
        }
        return readStorageJson<Record<string, SiteBoostConfig>>(BOOSTS_STORAGE_KEY, {});
      },
      save: async (origin: string, config: SiteBoostConfig) => {
        const normalized = normalizeBoostConfig(origin, config);
        try {
          await invoke<void>(IPC_INVOKE.BOOSTS_SAVE, { origin, config: normalized });
          const local = readStorageJson<Record<string, SiteBoostConfig>>(BOOSTS_STORAGE_KEY, {});
          local[origin] = normalized;
          writeStorageJson(BOOSTS_STORAGE_KEY, local);
        } catch (err) {
          console.error('[aetherClient] boosts.save failed:', err);
          throw err;
        }
      },
      delete: async (origin: string) => {
        try {
          await invoke<void>(IPC_INVOKE.BOOSTS_DELETE, origin);
          const local = readStorageJson<Record<string, SiteBoostConfig>>(BOOSTS_STORAGE_KEY, {});
          delete local[origin];
          writeStorageJson(BOOSTS_STORAGE_KEY, local);
        } catch (err) {
          console.error('[aetherClient] boosts.delete failed:', err);
          throw err;
        }
      },
      apply: async (tabId: string, css: string) => {
        try {
          await invoke<void>(IPC_INVOKE.TAB_APPLY_BOOST, { tabId, css });
        } catch (err) {
          console.error('[aetherClient] boosts.apply failed:', err);
          throw err;
        }
      },
      startZapper: (tabId?: string) =>
        invoke<{ ok: boolean; active?: boolean; error?: string }>(
          IPC_INVOKE.BOOST_START_ZAPPER,
          tabId ? { tabId } : {}
        ),
      stopZapper: (tabId?: string) =>
        invoke<{ ok: boolean; active?: boolean }>(
          IPC_INVOKE.BOOST_STOP_ZAPPER,
          tabId ? { tabId } : {}
        ),
    },
    readingList: {
      list: async () => {
        try {
          return await invoke<ReadingListItem[]>(IPC_INVOKE.READING_LIST_LIST);
        } catch (err) {
          logTransportDebug('readingList.list', err);
          return readStorageJson<ReadingListItem[]>(READING_LIST_KEY, []);
        }
      },
      add: async (item) => invoke<ReadingListItem>(IPC_INVOKE.READING_LIST_ADD, item),
      toggleRead: async (id) => {
        await invoke<void>(IPC_INVOKE.READING_LIST_TOGGLE_READ, id);
      },
      delete: async (id) => {
        await invoke<void>(IPC_INVOKE.READING_LIST_DELETE, id);
      },
    },
    notes: {
      get: async () => {
        const res = await invoke<string | { text?: string }>(IPC_INVOKE.NOTES_GET);
        if (isString(res)) return res;
        return isRecord(res) && isString(res.text) ? res.text : '';
      },
      save: async (text) => {
        await invoke<void>(IPC_INVOKE.NOTES_SAVE, text);
      },
    },
    sessions: {
      list: async () => {
        try {
          const res = await invoke<SessionSnapshot[]>(IPC_INVOKE.SESSIONS_LIST);
          if (Array.isArray(res)) return res;
        } catch (err) {
          logTransportDebug('sessions.list', err);
        }
        return readStorageJson<SessionSnapshot[]>(SESSIONS_STORAGE_KEY, []);
      },
      save: async (name, fallbackTabs) =>
        invoke<SessionSnapshot | null>(IPC_INVOKE.SESSIONS_SAVE, name, fallbackTabs),
      restore: async (id) => {
        await invoke<void>(IPC_INVOKE.SESSIONS_RESTORE, id);
      },
      delete: async (id) => {
        await invoke<void>(IPC_INVOKE.SESSIONS_DELETE, id);
      },
      restoreCrash: async () => {
        const raw = await invoke<unknown>(IPC_INVOKE.SESSION_RESTORE_CRASH);
        if (isRecord(raw)) {
          return {
            ok: Boolean(raw.ok),
            restoredCount: asOptionalNumber(raw.restoredCount),
          };
        }
        return normalizeOkResult(raw);
      },
    },
    importer: {
      detect: () => invoke<DetectedBrowser[]>(IPC_INVOKE.IMPORTER_DETECT),
      run: (
        browserIdOrOptions: string | (ImportOptions & { browserId: string }),
        options?: ImportOptions
      ) => {
        const payload = isString(browserIdOrOptions)
          ? { browserId: browserIdOrOptions, ...(options ?? {}) }
          : browserIdOrOptions;
        return invoke<ImportResult>(IPC_INVOKE.IMPORTER_RUN, payload);
      },
    },
    media: {
      list: () => invoke<MediaSessionInfo[]>(IPC_INVOKE.MEDIA_LIST),
      control: async (tabId, action) => {
        const raw = await invoke<unknown>(IPC_INVOKE.MEDIA_CONTROL, { tabId, action });
        return normalizeOkResult(raw);
      },
      redockPip: (tabId: string) =>
        invoke<{ ok: boolean; tabId?: string; workspaceId?: string; error?: string }>(
          IPC_INVOKE.MEDIA_REDOCK_PIP,
          { tabId }
        ),
    },
  };
}
