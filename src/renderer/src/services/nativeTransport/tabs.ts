import { IPC_INVOKE, type AetherAPI, type CreateTabOptions } from '@shared/ipc';
import {
  asArrayOrEmpty,
  asNumber,
  asOptionalNumber,
  asOptionalString,
  isBoolean,
  isFiniteNumber,
  isRecord,
  isString,
  parseSplitViewState,
  parseTabPayload,
} from '@shared/ipcValidation';
import type {
  ClosedTabEntry,
  HistoryEntry,
  ReaderModeContent,
  ScreenshotClip,
  ScreenshotMode,
  ScreenshotResult,
  SpaceRouteTestResult,
  SpaceRoutingRule,
  SplitLayoutPreset,
  SplitPaneSlot,
  SplitViewState,
  Tab,
  TabFolder,
  TabGroup,
  TabGroupColor,
  TabPinTier,
  ThemeMode,
  TranslateErrorCode,
  TranslatePageOptions,
  TranslatePageResult,
  TranslatePageStatus,
  TranslateRenderMode,
  TranslateTextOptions,
  Workspace,
  WorkspaceUpdate,
} from '@shared/types';
import { hasUnsafeUrlScheme } from '../../utils/format';
import {
  logTransportDebug,
  normalizeContextActionResult,
  normalizeOkResult,
  normalizePdfResult,
  normalizeScreenshotResult,
  stripTrackingParamsLocal,
  type NativeInvokeFn,
} from './core';

export type NativeTabsDomain = Required<
  Pick<
    AetherAPI,
    'tabs' | 'folders' | 'zoom' | 'screenshot' | 'groups' | 'workspaces' | 'splitView' | 'glance'
  >
>;

function normalizeFoldersArray(raw: unknown): TabFolder[] {
  if (Array.isArray(raw)) {
    return raw as TabFolder[];
  }
  if (isRecord(raw) && Array.isArray(raw.folders)) {
    return raw.folders as TabFolder[];
  }
  return [];
}

export function createNativeTabsDomain(invoke: NativeInvokeFn): NativeTabsDomain {
  return {
    tabs: {
      create: (options?: CreateTabOptions) => invoke<Tab>(IPC_INVOKE.TAB_CREATE, options),
      close: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_CLOSE, tabId),
      closeToRight: async (tabId: string) => {
        const res = await invoke<number | null | undefined>(
          IPC_INVOKE.TABS_CLOSE_TO_RIGHT,
          tabId
        );
        return asNumber(res, 0);
      },
      closeMany: async (tabIds: string[]) => {
        const res = await invoke<number | null | undefined>(
          IPC_INVOKE.TABS_CLOSE_MANY,
          tabIds
        );
        return asNumber(res, 0);
      },
      activate: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_ACTIVATE, tabId),
      reopenClosed: () => invoke<Tab | null>(IPC_INVOKE.TAB_REOPEN_CLOSED),
      getClosed: async () => {
        try {
          return await invoke<ClosedTabEntry[]>(IPC_INVOKE.TABS_GET_CLOSED);
        } catch (err) {
          logTransportDebug('tabs.getClosed', err);
          return [];
        }
      },
      duplicate: (tabId: string) => invoke<Tab | null>(IPC_INVOKE.TAB_DUPLICATE, tabId),
      togglePin: (tabId: string) => invoke<Tab | null>(IPC_INVOKE.TAB_PIN_TOGGLE, tabId),
      toggleMute: (tabId: string) => invoke<Tab | null>(IPC_INVOKE.TAB_MUTE_TOGGLE, tabId),
      reorder: (tabId: string, toIndexOrId: number | string, placeAfter = false) =>
        invoke<void>(IPC_INVOKE.TAB_REORDER, tabId, toIndexOrId, placeAfter),
      detachToWindow: async (
        tabId: string,
        position?: { screenX?: number; screenY?: number }
      ) =>
        normalizeOkResult(
          await invoke<unknown>(IPC_INVOKE.TAB_DETACH_TO_WINDOW, tabId, position ?? {})
        ),
      dragHover: async (active: boolean) => {
        try {
          await invoke<void>(IPC_INVOKE.TAB_DRAG_HOVER, active);
        } catch (err) {
          logTransportDebug('tabs.dragHover', err);
        }
      },
      navigate: (tabId: string, input: string) =>
        invoke<void>(IPC_INVOKE.TAB_NAVIGATE, tabId, input),
      goBack: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_GO_BACK, tabId),
      goForward: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_GO_FORWARD, tabId),
      getNavHistory: async (tabId: string, dir: 'back' | 'forward') => {
        try {
          const items = await invoke<HistoryEntry[]>(IPC_INVOKE.TAB_GET_NAV_HISTORY, tabId, dir);
          return asArrayOrEmpty(items);
        } catch (err) {
          logTransportDebug('tabs.getNavHistory', err);
          return [];
        }
      },
      reload: (tabId: string, ignoreCache?: boolean) =>
        invoke<void>(IPC_INVOKE.TAB_RELOAD, tabId, ignoreCache),
      stop: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_STOP, tabId),
      setZoom: (tabId: string, factor: number) =>
        invoke<number>(IPC_INVOKE.TAB_SET_ZOOM, tabId, factor),
      setScrollY: async (tabId: string, scrollY: number) => {
        const raw = await invoke<unknown>(IPC_INVOKE.TAB_SET_SCROLL_Y, tabId, scrollY);
        return Boolean(raw);
      },
      hibernate: (tabId: string) => invoke<boolean>(IPC_INVOKE.TAB_HIBERNATE, tabId),
      wake: (tabId: string) => invoke<boolean>(IPC_INVOKE.TAB_WAKE, tabId),
      hibernateInactive: () => invoke<number>(IPC_INVOKE.TAB_HIBERNATE_INACTIVE),
      findInPage: (
        tabId: string,
        text: string,
        options?: { forward?: boolean; matchCase?: boolean; findNext?: boolean }
      ) => invoke<void>(IPC_INVOKE.TAB_FIND_IN_PAGE, tabId, text, options),
      stopFind: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_STOP_FIND, tabId),
      toggleDevTools: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_TOGGLE_DEVTOOLS, tabId),
      captureScreenshot: async (tabId: string, mode?: ScreenshotMode, clip?: ScreenshotClip) => {
        const channel = mode ? IPC_INVOKE.SCREENSHOT_CAPTURE : IPC_INVOKE.TAB_CAPTURE_SCREENSHOT;
        const payload = mode
          ? clip
            ? { tabId, mode, clip }
            : { tabId, mode }
          : tabId;
        const raw = await invoke<Partial<ScreenshotResult> | null>(channel, payload);
        return normalizeScreenshotResult(raw, mode ?? 'visible');
      },
      print: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_PRINT, tabId),
      printToPdf: async (tabId: string) => {
        const raw = await invoke<unknown>(IPC_INVOKE.TAB_SAVE_PDF, tabId);
        return normalizePdfResult(raw);
      },
      getReaderContent: (tabId: string) =>
        invoke<ReaderModeContent | null>(IPC_INVOKE.TAB_GET_READER_CONTENT, tabId),
      setGroup: (tabId: string, groupId: string | null) =>
        invoke<void>(IPC_INVOKE.TAB_SET_GROUP, tabId, groupId),
      moveToWorkspace: (tabId: string, workspaceId: string) =>
        invoke<void>(IPC_INVOKE.TAB_MOVE_TO_WORKSPACE, tabId, workspaceId),
      togglePip: async (tabId: string) => {
        const raw = await invoke<unknown>(IPC_INVOKE.TAB_PIP, tabId);
        if (isRecord(raw)) {
          const error = asOptionalString(raw.error);
          return {
            ok: Boolean(raw.ok),
            ...(error !== undefined ? { error } : {}),
          };
        }
        return normalizeOkResult(raw);
      },
      translate: (tabId: string, targetLang: string) =>
        invoke<void>(IPC_INVOKE.TAB_TRANSLATE, tabId, targetLang),
      translateInPlace: async (
        tabId: string,
        targetLang: string,
        options?: TranslatePageOptions
      ): Promise<TranslatePageResult> => {
        const payload = {
          tabId,
          targetLang,
          ...(options?.sourceLang ? { sourceLang: options.sourceLang } : {}),
          ...(options?.mode ? { mode: options.mode } : {}),
          ...(options?.requestId ? { requestId: options.requestId } : {}),
        };
        const raw = await invoke<unknown>(IPC_INVOKE.TAB_TRANSLATE_IN_PLACE, payload);
        if (isRecord(raw)) {
          const errorCode = asOptionalString(raw.errorCode) as TranslateErrorCode | undefined;
          const error = asOptionalString(raw.error);
          const status = asOptionalString(raw.status) as TranslatePageStatus | undefined;
          const mode = asOptionalString(raw.mode) as TranslateRenderMode | undefined;
          const detectedSourceLang = asOptionalString(raw.detectedSourceLang);
          const resolvedTargetLang = asOptionalString(raw.targetLang);
          const provider = asOptionalString(raw.provider);
          const count = asOptionalNumber(raw.count);
          const totalCount = asOptionalNumber(raw.totalCount);
          const skippedCount = asOptionalNumber(raw.skippedCount);
          return {
            ok: raw.ok !== false && status !== 'error',
            ...(status !== undefined ? { status } : {}),
            ...(count !== undefined ? { count } : {}),
            ...(totalCount !== undefined ? { totalCount } : {}),
            ...(skippedCount !== undefined ? { skippedCount } : {}),
            ...(detectedSourceLang !== undefined ? { detectedSourceLang } : {}),
            ...(resolvedTargetLang !== undefined ? { targetLang: resolvedTargetLang } : {}),
            ...(mode !== undefined ? { mode } : {}),
            ...(provider !== undefined ? { provider } : {}),
            ...(errorCode !== undefined ? { errorCode } : {}),
            ...(error !== undefined ? { error } : {}),
          };
        }
        return normalizeOkResult(raw);
      },
      translateRestore: async (tabId: string) => {
        const raw = await invoke<unknown>(IPC_INVOKE.TAB_TRANSLATE_RESTORE, { tabId });
        if (isRecord(raw)) {
          const errorCode = asOptionalString(raw.errorCode) as TranslateErrorCode | undefined;
          const error = asOptionalString(raw.error);
          return {
            ok: Boolean(raw.ok ?? true),
            ...(errorCode !== undefined ? { errorCode } : {}),
            ...(error !== undefined ? { error } : {}),
          };
        }
        return normalizeOkResult(raw);
      },
      translateCancel: async (tabId: string, requestId?: string) => {
        const raw = await invoke<unknown>(IPC_INVOKE.TAB_TRANSLATE_CANCEL, {
          tabId,
          ...(requestId ? { requestId } : {}),
        });
        if (isRecord(raw)) {
          const errorCode = asOptionalString(raw.errorCode) as TranslateErrorCode | undefined;
          const error = asOptionalString(raw.error);
          return {
            ok: Boolean(raw.ok ?? true),
            ...(isBoolean(raw.cancelled) ? { cancelled: raw.cancelled } : {}),
            ...(errorCode !== undefined ? { errorCode } : {}),
            ...(error !== undefined ? { error } : {}),
          };
        }
        return normalizeOkResult(raw);
      },
      translateSetMode: async (tabId: string, mode: TranslateRenderMode) => {
        const raw = await invoke<unknown>(IPC_INVOKE.TAB_TRANSLATE_SET_MODE, {
          tabId,
          mode,
        });
        if (isRecord(raw)) {
          const errorCode = asOptionalString(raw.errorCode) as TranslateErrorCode | undefined;
          const error = asOptionalString(raw.error);
          const status = asOptionalString(raw.status) as TranslatePageStatus | undefined;
          const resolvedMode = asOptionalString(raw.mode) as TranslateRenderMode | undefined;
          return {
            ok: Boolean(raw.ok ?? true),
            ...(status !== undefined ? { status } : {}),
            ...(resolvedMode !== undefined ? { mode: resolvedMode } : {}),
            ...(errorCode !== undefined ? { errorCode } : {}),
            ...(error !== undefined ? { error } : {}),
          };
        }
        return normalizeOkResult(raw);
      },
      translateText: async (
        text: string,
        targetLang: string,
        options?: TranslateTextOptions
      ) => {
        const raw = await invoke<unknown>(IPC_INVOKE.TRANSLATE_TEXT, {
          text,
          targetLang,
          ...(options?.sourceLang ? { sourceLang: options.sourceLang } : {}),
          ...(options?.tabId ? { tabId: options.tabId } : {}),
          ...(options?.requestId ? { requestId: options.requestId } : {}),
        });
        if (isRecord(raw)) {
          const translatedText = asOptionalString(raw.translatedText);
          const detectedSourceLang = asOptionalString(raw.detectedSourceLang);
          const resolvedTargetLang = asOptionalString(raw.targetLang);
          const provider = asOptionalString(raw.provider);
          const errorCode = asOptionalString(raw.errorCode) as TranslateErrorCode | undefined;
          const error = asOptionalString(raw.error);
          return {
            ok: isBoolean(raw.ok) ? raw.ok : !error && !errorCode,
            ...(translatedText !== undefined ? { translatedText } : {}),
            ...(detectedSourceLang !== undefined ? { detectedSourceLang } : {}),
            ...(resolvedTargetLang !== undefined ? { targetLang: resolvedTargetLang } : {}),
            ...(provider !== undefined ? { provider } : {}),
            ...(isBoolean(raw.cached) ? { cached: raw.cached } : {}),
            ...(isBoolean(raw.truncated) ? { truncated: raw.truncated } : {}),
            ...(errorCode !== undefined ? { errorCode } : {}),
            ...(error !== undefined ? { error } : {}),
          };
        }
        return { ok: false, errorCode: 'parse-error' as TranslateErrorCode };
      },
      contextAction: async (tabId: string, action: string, payload?: string) => {
        const raw = await invoke<unknown>(IPC_INVOKE.TAB_CONTEXT_ACTION, {
          tabId,
          action,
          payload,
        });
        return normalizeContextActionResult(raw);
      },
      copyCleanUrl: async (tabId: string, fallbackUrl = '') => {
        let fallbackClean = '';
        try {
          const res = await invoke<string | { ok?: boolean; url?: string }>(
            IPC_INVOKE.TAB_COPY_CLEAN_URL,
            { tabId }
          );
          if (isString(res) && res && !hasUnsafeUrlScheme(res)) return res;
          if (isRecord(res) && isString(res.url) && res.url && !hasUnsafeUrlScheme(res.url)) {
            if (res.ok !== false) return res.url;
            fallbackClean = res.url;
          }
        } catch (err) {
          logTransportDebug('tabs.copyCleanUrl', err);
        }
        const clean = fallbackClean || stripTrackingParamsLocal(fallbackUrl);
        if (!clean) return '';
        if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
          await navigator.clipboard.writeText(clean);
          return clean;
        }
        throw new Error('Clipboard write unavailable');
      },
      viewSource: (tabId: string) => invoke<void>(IPC_INVOKE.TAB_VIEW_SOURCE, tabId),
      archiveToday: async (olderThanHours?: number) => {
        const res = await invoke<
          number | { archivedCount?: number; count?: number } | null
        >(
          IPC_INVOKE.TABS_ARCHIVE_TODAY,
          olderThanHours !== undefined
            ? { olderThanHours, maxAgeMs: olderThanHours * 3_600_000 }
            : {}
        );
        if (isFiniteNumber(res)) return res;
        if (isRecord(res)) {
          if (isFiniteNumber(res.archivedCount)) return res.archivedCount;
          if (isFiniteNumber(res.count)) return res.count;
        }
        return 0;
      },
      setPinTier: (tabId: string, pinTier: TabPinTier, essentialContainerId?: string) =>
        invoke<Tab | null>(IPC_INVOKE.TAB_SET_PIN_TIER, {
          tabId,
          pinTier,
          ...(essentialContainerId !== undefined ? { essentialContainerId } : {}),
        }),
      setFolder: (tabId: string, folderId: string | null) =>
        invoke<Tab | null>(IPC_INVOKE.TAB_SET_FOLDER, { tabId, folderId }),
    },
    folders: {
      upsert: async (folder: TabFolder) =>
        normalizeFoldersArray(await invoke<unknown>(IPC_INVOKE.FOLDERS_UPSERT, folder)),
      delete: async (folderId: string) =>
        normalizeFoldersArray(await invoke<unknown>(IPC_INVOKE.FOLDERS_DELETE, folderId)),
      refreshLive: async (folderId?: string) =>
        normalizeFoldersArray(
          await invoke<unknown>(
            IPC_INVOKE.FOLDERS_REFRESH_LIVE,
            folderId ? { folderId } : {}
          )
        ),
    },
    zoom: {
      get: async (origin: string) => {
        const res = await invoke<number | null | undefined>(IPC_INVOKE.ZOOM_GET, origin);
        return asNumber(res, 1.0);
      },
      set: async (origin: string, factor: number) => {
        const res = await invoke<number | null | undefined>(IPC_INVOKE.ZOOM_SET, origin, factor);
        return asNumber(res, factor);
      },
    },
    screenshot: {
      capture: async (mode: ScreenshotMode, clip?: ScreenshotClip) => {
        const raw = clip
          ? await invoke<Partial<ScreenshotResult> | null>(IPC_INVOKE.SCREENSHOT_CAPTURE, mode, clip)
          : await invoke<Partial<ScreenshotResult> | null>(IPC_INVOKE.SCREENSHOT_CAPTURE, mode);
        return normalizeScreenshotResult(raw, mode);
      },
    },
    groups: {
      create: (name: string, color: TabGroupColor, workspaceId?: string) =>
        invoke<TabGroup>(IPC_INVOKE.GROUP_CREATE, name, color, workspaceId),
      update: (
        groupId: string,
        patch: Partial<Pick<TabGroup, 'name' | 'color' | 'collapsed'>>
      ) => invoke<TabGroup | null>(IPC_INVOKE.GROUP_UPDATE, groupId, patch),
      delete: (groupId: string) => invoke<void>(IPC_INVOKE.GROUP_DELETE, groupId),
    },
    workspaces: {
      create: (
        name: string,
        icon: string,
        color: TabGroupColor,
        isPrivate?: boolean,
        strictIsolation?: boolean,
        themeOverride?: ThemeMode | '',
        accentOverride?: string
      ) =>
        invoke<Workspace>(
          IPC_INVOKE.WORKSPACE_CREATE,
          name,
          icon,
          color,
          isPrivate,
          strictIsolation,
          ...(themeOverride !== undefined || accentOverride !== undefined
            ? [themeOverride ?? '', accentOverride ?? '']
            : [])
        ),
      switch: (workspaceId: string, targetTabId?: string) =>
        targetTabId
          ? invoke<void>(IPC_INVOKE.WORKSPACE_SWITCH, workspaceId, targetTabId)
          : invoke<void>(IPC_INVOKE.WORKSPACE_SWITCH, workspaceId),
      update: (
        workspaceId: string,
        patch: Partial<Omit<WorkspaceUpdate, 'id'>>
      ) => invoke<Workspace | null>(IPC_INVOKE.WORKSPACE_UPDATE, workspaceId, patch),
      delete: (workspaceId: string) => invoke<void>(IPC_INVOKE.WORKSPACE_DELETE, workspaceId),
      setRoutingRules: (workspaceId: string, rules: SpaceRoutingRule[]) =>
        invoke<Workspace | null>(IPC_INVOKE.WORKSPACE_SET_ROUTING_RULES, { workspaceId, rules }),
      testRoute: (url: string, currentWorkspaceId?: string, openerTabId?: string | null) =>
        invoke<SpaceRouteTestResult>(IPC_INVOKE.WORKSPACE_TEST_ROUTE, {
          url,
          currentWorkspaceId,
          openerTabId,
        }),
      lock: async (workspaceId: string) => {
        const raw = await invoke<{ ok?: boolean; locked?: boolean } | boolean>(
          IPC_INVOKE.WORKSPACE_LOCK,
          workspaceId
        );
        if (isBoolean(raw)) return { ok: raw, locked: raw };
        if (isRecord(raw)) {
          return { ok: Boolean(raw.ok ?? true), locked: Boolean(raw.locked ?? true) };
        }
        return { ok: true, locked: true };
      },
      unlock: async (workspaceId: string, masterPassword?: string) => {
        const raw = await invoke<{ ok?: boolean; locked?: boolean; outcome?: string } | boolean>(
          IPC_INVOKE.WORKSPACE_UNLOCK,
          masterPassword !== undefined ? { workspaceId, masterPassword } : workspaceId
        );
        if (isBoolean(raw)) return { ok: raw, locked: !raw };
        if (isRecord(raw)) {
          return {
            ok: Boolean(raw.ok ?? true),
            locked: Boolean(raw.locked ?? false),
            ...(asOptionalString(raw.outcome) !== undefined
              ? { outcome: asOptionalString(raw.outcome) }
              : {}),
          };
        }
        return { ok: true, locked: false };
      },
    },
    splitView: {
      enable: (leftTabId?: string, rightTabId?: string) =>
        invoke<SplitViewState>(IPC_INVOKE.SPLIT_ENABLE, leftTabId, rightTabId),
      disable: () => invoke<SplitViewState>(IPC_INVOKE.SPLIT_DISABLE),
      setRatio: (ratio: number) => invoke<SplitViewState>(IPC_INVOKE.SPLIT_SET_RATIO, ratio),
      swap: () => invoke<SplitViewState>(IPC_INVOKE.SPLIT_SWAP),
      setActivePane: (pane: 'left' | 'right' | number) =>
        invoke<SplitViewState>(IPC_INVOKE.SPLIT_SET_ACTIVE_PANE, pane),
      setLayout: (layout: SplitLayoutPreset) =>
        invoke<SplitViewState>(IPC_INVOKE.SPLIT_SET_LAYOUT, layout),
      setPanes: (panes: SplitPaneSlot[]) =>
        invoke<SplitViewState>(IPC_INVOKE.SPLIT_SET_PANES, panes),
      setRatios: (ratios: { ratio?: number; secondaryRatio?: number; crossRatio?: number }) =>
        invoke<SplitViewState>(IPC_INVOKE.SPLIT_SET_RATIOS, ratios),
    },
    glance: {
      open: async (url: string, sourceTabId?: string | null) => {
        const raw = await invoke<unknown>(IPC_INVOKE.GLANCE_OPEN, {
          url,
          sourceTabId,
          parentTabId: sourceTabId,
        });
        const unwrapped = isRecord(raw) && isRecord(raw.glance) ? raw.glance : raw;
        if (isRecord(unwrapped)) {
          return {
            open: Boolean(unwrapped.open ?? unwrapped.isOpen ?? true),
            url: asOptionalString(unwrapped.url) ?? url,
            title: asOptionalString(unwrapped.title) ?? null,
            sourceTabId:
              asOptionalString(unwrapped.sourceTabId) ??
              asOptionalString(unwrapped.parentTabId) ??
              sourceTabId ??
              null,
            workspaceId: asOptionalString(unwrapped.workspaceId) ?? null,
            faviconUrl: asOptionalString(unwrapped.faviconUrl) ?? null,
            loading: Boolean(unwrapped.loading ?? false),
          };
        }
        return { open: true, url, sourceTabId: sourceTabId ?? null, loading: false };
      },
      close: async () => {
        await invoke<unknown>(IPC_INVOKE.GLANCE_CLOSE);
        return { open: false, url: null, sourceTabId: null, loading: false };
      },
      promoteToTab: async () => {
        const raw = await invoke<unknown>(IPC_INVOKE.GLANCE_PROMOTE_TO_TAB);
        const unwrapped = isRecord(raw) && 'tab' in raw ? raw.tab : raw;
        return parseTabPayload(unwrapped);
      },
      promoteToSplit: async () => {
        const raw = await invoke<unknown>(IPC_INVOKE.GLANCE_PROMOTE_TO_SPLIT);
        const unwrapped = isRecord(raw) && 'splitView' in raw ? raw.splitView : raw;
        return (
          parseSplitViewState(unwrapped) ?? {
            enabled: false,
            leftTabId: null,
            rightTabId: null,
            activePane: 'left',
            ratio: 0.5,
          }
        );
      },
    },
  };
}
