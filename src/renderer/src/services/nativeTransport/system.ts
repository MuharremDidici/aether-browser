import { IPC_INVOKE, type AetherAPI, type AiDraftConfig } from '@shared/ipc';
import {
  asOptionalNumber,
  asOptionalString,
  isBoolean,
  isRecord,
  parsePwaManifestSummary,
} from '@shared/ipcValidation';
import type {
  AetherModManifest,
  AiCaptureTabScreenshotResult,
  AiChatMessage,
  AiChatResponse,
  AiImageAttachment,
  AiModelsResponse,
  AiPosture,
  AiRewriteMode,
  AiRewriteResponse,
  AiStreamStartResponse,
  AppInstallStatus,
  AppUpdateState,
  BrowserProfile,
  BrowserSettings,
  BrowserSnapshot,
  ChromeLayoutInsets,
  EcoMode,
  EcoPolicy,
  ExtensionInstallResult,
  ExtensionsManifest,
  MemoryFact,
  OverlayCutoutRect,
  PilotBoostResult,
  PilotRunRpcResult,
  PilotRunStartParams,
  PilotRunState,
  PilotRunStatusResult,
  PilotSkillManifest,
  PilotStatus,
  PilotTidyResult,
  ProfileSwitchResult,
  ProfilesManifest,
  PwaManifestSummary,
  RagQueryResult,
  ResourceLimiterConfig,
  ScheduledPilotTask,
  SidebarAppState,
  SystemMetrics,
  VoiceSessionState,
  WindowState,
  WorkCanvas,
  WorkExpedition,
} from '@shared/types';
import type { OverlayCutoutViewportMeta } from '@shared/types/tabs';
import type { FolderPickResult } from '@shared/security-types';
import { logTransportDebug, normalizeOkResult, type NativeInvokeFn } from './core';

export type NativeSystemDomain = Required<
  Pick<
    AetherAPI,
    | 'app'
    | 'window'
    | 'shell'
    | 'dialog'
    | 'settings'
    | 'performance'
    | 'extensions'
    | 'profiles'
    | 'sidebar'
    | 'ai'
    | 'updater'
    | 'shortcuts'
    | 'pilot'
    | 'rag'
    | 'voice'
    | 'pwa'
    | 'mods'
  >
>;

function normalizeModsArray(raw: unknown): AetherModManifest[] {
  if (Array.isArray(raw)) {
    return raw as AetherModManifest[];
  }
  if (isRecord(raw) && Array.isArray(raw.mods)) {
    return raw.mods as AetherModManifest[];
  }
  return [];
}

function normalizePwaList(raw: unknown): PwaManifestSummary[] {
  if (Array.isArray(raw)) {
    return raw as PwaManifestSummary[];
  }
  if (isRecord(raw) && Array.isArray(raw.apps)) {
    return raw.apps as PwaManifestSummary[];
  }
  if (isRecord(raw) && Array.isArray(raw.installedPwas)) {
    return raw.installedPwas as PwaManifestSummary[];
  }
  return [];
}

export function createNativeSystemDomain(
  invoke: NativeInvokeFn,
  postMessage: (message: string) => void
): NativeSystemDomain {
  return {
    app: {
      getSnapshot: () => invoke<BrowserSnapshot>(IPC_INVOKE.APP_GET_SNAPSHOT),
      getInstallStatus: () => invoke<AppInstallStatus>(IPC_INVOKE.APP_INSTALL_STATUS),
      installToWindows: (desktopShortcut = true) =>
        invoke<AppInstallStatus>(IPC_INVOKE.APP_INSTALL_WINDOWS, { desktopShortcut }),
      openDefaultApps: () => invoke<boolean>(IPC_INVOKE.APP_OPEN_DEFAULT_APPS),
    },
    window: {
      chromeReady: () => invoke<boolean>(IPC_INVOKE.CHROME_READY),
      newWindow: async (options?: { url?: string; isPrivate?: boolean; workspaceId?: string }) =>
        normalizeOkResult(await invoke<unknown>(IPC_INVOKE.WINDOW_NEW, options ?? {})),
      startDrag: (tabId?: string) => {
        try {
          postMessage(
            JSON.stringify({
              id: `drag_${Date.now()}`,
              channel: IPC_INVOKE.WINDOW_START_DRAG,
              args: tabId ? [tabId] : [],
            })
          );
        } catch (err) {
          logTransportDebug('window.startDrag', err);
        }
      },
      minimize: () => invoke<void>(IPC_INVOKE.WINDOW_MINIMIZE),
      toggleMaximize: () => invoke<WindowState>(IPC_INVOKE.WINDOW_MAXIMIZE_TOGGLE),
      close: () => invoke<void>(IPC_INVOKE.WINDOW_CLOSE),
      toggleFullScreen: () => invoke<WindowState>(IPC_INVOKE.WINDOW_FULLSCREEN_TOGGLE),
      setInsets: (insets: ChromeLayoutInsets) => invoke<void>(IPC_INVOKE.WINDOW_SET_INSETS, insets),
      setOverlayVisible: (visible: boolean) =>
        invoke<void>(IPC_INVOKE.WINDOW_SET_OVERLAY_VISIBLE, visible),
      setOverlayCutouts: (
        rects: OverlayCutoutRect[],
        interactive = false,
        preserveChromeFocus?: boolean,
        viewportMeta?: OverlayCutoutViewportMeta
      ) => {
        const payload: {
          rects: OverlayCutoutRect[];
          interactive: boolean;
          preserveChromeFocus?: boolean;
          devicePixelRatio?: number;
          viewportWidth?: number;
          viewportHeight?: number;
        } = {
          rects,
          interactive,
          preserveChromeFocus,
        };
        if (
          viewportMeta?.devicePixelRatio !== undefined &&
          Number.isFinite(viewportMeta.devicePixelRatio) &&
          viewportMeta.devicePixelRatio > 0
        ) {
          payload.devicePixelRatio = viewportMeta.devicePixelRatio;
        }
        if (
          viewportMeta?.viewportWidth !== undefined &&
          Number.isFinite(viewportMeta.viewportWidth) &&
          viewportMeta.viewportWidth >= 0
        ) {
          payload.viewportWidth = viewportMeta.viewportWidth;
        }
        if (
          viewportMeta?.viewportHeight !== undefined &&
          Number.isFinite(viewportMeta.viewportHeight) &&
          viewportMeta.viewportHeight >= 0
        ) {
          payload.viewportHeight = viewportMeta.viewportHeight;
        }
        return invoke<void>(IPC_INVOKE.WINDOW_SET_OVERLAY_CUTOUTS, payload);
      },
    },
    shell: {
      showFileInFolder: (filePath: string) =>
        invoke<boolean>(IPC_INVOKE.SHELL_SHOW_FILE_IN_FOLDER, filePath),
    },
    dialog: {
      pickFolder: async (initialDir?: string): Promise<FolderPickResult> => {
        const raw = await invoke<{ canceled?: boolean; path?: string | null } | null>(
          IPC_INVOKE.DIALOG_PICK_FOLDER,
          { initialDir }
        );
        const rawPath = isRecord(raw) ? asOptionalString(raw.path) : undefined;
        const path = rawPath && rawPath.length > 0 ? rawPath : undefined;
        return {
          canceled: isRecord(raw) && isBoolean(raw.canceled) ? raw.canceled : !path,
          path,
        };
      },
    },
    settings: {
      get: () => invoke<BrowserSettings>(IPC_INVOKE.SETTINGS_GET),
      update: (patch: Partial<BrowserSettings>) =>
        invoke<BrowserSettings>(IPC_INVOKE.SETTINGS_UPDATE, patch),
    },
    performance: {
      getMetrics: () => invoke<SystemMetrics>(IPC_INVOKE.PERF_GET_METRICS),
      setEcoMode: (mode: EcoMode) => invoke<EcoPolicy>(IPC_INVOKE.PERF_SET_ECO_MODE, mode),
      updateEcoPolicy: (patch: Partial<EcoPolicy>) =>
        invoke<EcoPolicy>(IPC_INVOKE.PERF_UPDATE_ECO_POLICY, patch),
      updateLimiter: (patch: Partial<ResourceLimiterConfig>) =>
        invoke<ResourceLimiterConfig>(IPC_INVOKE.PERF_UPDATE_LIMITER, patch),
      trimMemory: async () => {
        const raw = await invoke<unknown>(IPC_INVOKE.PERF_TRIM_MEMORY);
        if (isRecord(raw)) {
          return {
            ok: Boolean(raw.ok ?? true),
            freedMB: asOptionalNumber(raw.freedMB),
          };
        }
        return normalizeOkResult(raw);
      },
      killTab: (tabId: string) => invoke<boolean>(IPC_INVOKE.PERF_KILL_TAB, tabId),
      setTelemetryActive: async (active: boolean) => {
        const raw = await invoke<unknown>(IPC_INVOKE.PERF_SET_TELEMETRY_ACTIVE, active);
        return Boolean(raw);
      },
    },
    extensions: {
      list: () => invoke<ExtensionsManifest>(IPC_INVOKE.EXTENSIONS_LIST),
      installUnpacked: (path?: string) =>
        path
          ? invoke<ExtensionInstallResult>(IPC_INVOKE.EXTENSIONS_INSTALL_UNPACKED, { path })
          : invoke<ExtensionInstallResult>(IPC_INVOKE.EXTENSIONS_INSTALL_UNPACKED),
      installArchive: (path?: string) =>
        path
          ? invoke<ExtensionInstallResult>(IPC_INVOKE.EXTENSIONS_INSTALL_ARCHIVE, { path })
          : invoke<ExtensionInstallResult>(IPC_INVOKE.EXTENSIONS_INSTALL_ARCHIVE),
      toggle: (id: string, enabled: boolean) =>
        invoke<ExtensionsManifest>(IPC_INVOKE.EXTENSIONS_TOGGLE, { id, enabled }),
      remove: (id: string) => invoke<ExtensionsManifest>(IPC_INVOKE.EXTENSIONS_REMOVE, id),
      pin: (id: string, pinned: boolean) =>
        invoke<ExtensionsManifest>(IPC_INVOKE.EXTENSIONS_PIN, { id, pinned }),
    },
    profiles: {
      list: () => invoke<ProfilesManifest>(IPC_INVOKE.PROFILES_LIST),
      create: (payload: string | { name: string; avatarColor?: string; avatarEmoji?: string }) =>
        invoke<BrowserProfile>(IPC_INVOKE.PROFILES_CREATE, payload),
      update: (patch: { id: string; name?: string; avatarColor?: string; avatarEmoji?: string }) =>
        invoke<BrowserProfile>(IPC_INVOKE.PROFILES_UPDATE, patch),
      delete: (id: string) => invoke<ProfilesManifest>(IPC_INVOKE.PROFILES_DELETE, id),
      switch: (id: string) => invoke<ProfileSwitchResult>(IPC_INVOKE.PROFILES_SWITCH, id),
    },
    sidebar: {
      getState: () => invoke<SidebarAppState>(IPC_INVOKE.SIDEBAR_GET_STATE),
      openApp: (payload: { appId: string; url: string; width?: number }) =>
        invoke<SidebarAppState>(IPC_INVOKE.SIDEBAR_OPEN_APP, payload),
      closeApp: () => invoke<SidebarAppState>(IPC_INVOKE.SIDEBAR_CLOSE_APP),
      resize: (width: number) => invoke<SidebarAppState>(IPC_INVOKE.SIDEBAR_RESIZE, width),
      navigate: (url: string) => invoke<SidebarAppState>(IPC_INVOKE.SIDEBAR_NAVIGATE, url),
    },
    ai: {
      chat: (
        messages: AiChatMessage[],
        options?: {
          tabId?: string;
          includePageContext?: boolean;
          contextTabIds?: string[];
          includeMemory?: boolean;
          attachments?: AiImageAttachment[];
          draftConfig?: AiDraftConfig;
          requestId?: string;
        },
        draftConfig?: AiDraftConfig
      ) => {
        const resolvedDraft = draftConfig ?? options?.draftConfig;
        return invoke<AiChatResponse>(IPC_INVOKE.AI_CHAT, {
          messages,
          ...(options ?? {}),
          ...(resolvedDraft ? { draftConfig: resolvedDraft } : {}),
        });
      },
      chatStream: (
        messages: AiChatMessage[],
        options?: {
          tabId?: string;
          includePageContext?: boolean;
          contextTabIds?: string[];
          includeMemory?: boolean;
          summarizeLang?: string;
          attachments?: AiImageAttachment[];
          draftConfig?: AiDraftConfig;
          requestId?: string;
        },
        draftConfig?: AiDraftConfig
      ) => {
        const resolvedDraft = draftConfig ?? options?.draftConfig;
        return invoke<AiStreamStartResponse>(IPC_INVOKE.AI_CHAT_STREAM, {
          messages,
          ...(options ?? {}),
          ...(resolvedDraft ? { draftConfig: resolvedDraft } : {}),
        });
      },
      summarizeTab: (tabId: string, language?: string) =>
        invoke<AiChatResponse>(IPC_INVOKE.AI_SUMMARIZE_TAB, { tabId, language }),
      rewriteSelection: (options: {
        text: string;
        mode: AiRewriteMode;
        tabId?: string;
        lang?: string;
        customPrompt?: string;
        draftConfig?: AiDraftConfig;
        requestId?: string;
      }) => invoke<AiRewriteResponse>(IPC_INVOKE.AI_REWRITE_SELECTION, options),
      listModels: (endpoint?: string) =>
        invoke<AiModelsResponse>(IPC_INVOKE.AI_LIST_MODELS, { endpoint }),
      captureTabScreenshot: (tabId?: string) =>
        invoke<AiCaptureTabScreenshotResult>(
          IPC_INVOKE.AI_CAPTURE_TAB_SCREENSHOT,
          tabId ? { tabId } : {}
        ),
      cancel: async (requestId?: string) => {
        const raw = await invoke<unknown>(
          IPC_INVOKE.AI_CANCEL,
          requestId !== undefined ? { requestId } : {}
        );
        if (isBoolean(raw)) return raw;
        return normalizeOkResult(raw).ok;
      },
    },
    updater: {
      getState: () => invoke<AppUpdateState>(IPC_INVOKE.UPDATER_GET_STATE),
      check: () => invoke<AppUpdateState>(IPC_INVOKE.UPDATER_CHECK),
      download: () => invoke<AppUpdateState>(IPC_INVOKE.UPDATER_DOWNLOAD),
      installAndRestart: () =>
        invoke<{ ok: boolean }>(IPC_INVOKE.UPDATER_INSTALL_AND_RESTART),
    },
    shortcuts: {
      setRecording: async (recording: boolean) => {
        await invoke<void>(IPC_INVOKE.SHORTCUTS_SET_RECORDING, recording);
      },
    },
    pilot: {
      setPosture: (posture: AiPosture) =>
        invoke<PilotStatus>(IPC_INVOKE.PILOT_SET_POSTURE, posture),
      getStatus: () => invoke<PilotStatus>(IPC_INVOKE.PILOT_GET_STATUS),
      checkpointApprove: async (challengeId: string) =>
        normalizeOkResult(await invoke<unknown>(IPC_INVOKE.PILOT_CHECKPOINT_APPROVE, challengeId)),
      checkpointReject: async (challengeId: string) =>
        normalizeOkResult(await invoke<unknown>(IPC_INVOKE.PILOT_CHECKPOINT_REJECT, challengeId)),
      tidyTabs: (workspaceId?: string, apply?: boolean) =>
        invoke<PilotTidyResult>(IPC_INVOKE.PILOT_TIDY_TABS, {
          ...(workspaceId ? { workspaceId } : {}),
          ...(apply !== undefined ? { apply } : {}),
        }),
      generateBoost: (origin: string, prompt: string) =>
        invoke<PilotBoostResult>(IPC_INVOKE.PILOT_GENERATE_BOOST, { origin, prompt }),
      memoryList: (query?: string) =>
        invoke<MemoryFact[]>(IPC_INVOKE.PILOT_MEMORY_LIST, query ? { query } : {}),
      memoryUpsert: (fact: Partial<MemoryFact> & { key: string; value: string }) =>
        invoke<MemoryFact>(IPC_INVOKE.PILOT_MEMORY_UPSERT, fact),
      memoryDelete: async (id: string) => {
        const raw = await invoke<unknown>(IPC_INVOKE.PILOT_MEMORY_DELETE, id);
        if (isBoolean(raw)) return raw;
        if (isRecord(raw)) return Boolean(raw.deleted ?? raw.ok);
        return Boolean(raw);
      },
      runStart: (params: PilotRunStartParams) =>
        invoke<PilotRunRpcResult>(IPC_INVOKE.PILOT_RUN_START, params),
      runCancel: (runId: string) =>
        invoke<PilotRunRpcResult>(IPC_INVOKE.PILOT_RUN_CANCEL, { runId }),
      runStatus: (runId?: string) =>
        invoke<PilotRunStatusResult>(IPC_INVOKE.PILOT_RUN_STATUS, runId ? { runId } : {}),
      skillsList: () =>
        invoke<PilotSkillManifest[] | { ok: boolean; skills?: PilotSkillManifest[]; error?: string }>(
          IPC_INVOKE.PILOT_SKILLS_LIST
        ),
      skillsUpsert: (manifest: PilotSkillManifest) =>
        invoke<
          | PilotSkillManifest
          | { ok: boolean; skill?: PilotSkillManifest; skills?: PilotSkillManifest[]; error?: string }
        >(IPC_INVOKE.PILOT_SKILLS_UPSERT, { skill: manifest }),
      skillsDelete: (id: string) =>
        invoke<
          | boolean
          | {
              ok: boolean;
              deleted?: boolean;
              deletedId?: string;
              skills?: PilotSkillManifest[];
              error?: string;
            }
        >(IPC_INVOKE.PILOT_SKILLS_DELETE, { id }),
      skillsRun: (params: { skillId: string; goal: string; tabId?: string; tabIds?: string[] }) =>
        invoke<{
          ok: boolean;
          kind?: 'expedition' | 'pilotRun';
          skillId?: string;
          expedition?: WorkExpedition;
          canvas?: WorkCanvas | null;
          run?: PilotRunState;
          error?: string;
        }>(IPC_INVOKE.PILOT_SKILLS_RUN, params),
      workExpeditionStart: (params: { goal: string; tabIds?: string[]; maxSteps?: number }) =>
        invoke<{
          ok: boolean;
          expedition?: WorkExpedition;
          canvas?: WorkCanvas | null;
          expeditions?: WorkExpedition[];
          error?: string;
        }>(IPC_INVOKE.WORK_EXPEDITION_START, params),
      workExpeditionCancel: (id: string) =>
        invoke<{
          ok: boolean;
          expedition?: WorkExpedition | null;
          cancelled?: boolean;
          error?: string;
        }>(IPC_INVOKE.WORK_EXPEDITION_CANCEL, { expeditionId: id }),
      workCanvasGet: (expeditionId?: string) =>
        invoke<{
          ok: boolean;
          activeExpeditionId?: string | null;
          expeditions?: WorkExpedition[];
          canvas?: WorkCanvas | null;
          error?: string;
        }>(IPC_INVOKE.WORK_CANVAS_GET, expeditionId ? { expeditionId } : {}),
      workCanvasExportMd: (expeditionId?: string) =>
        invoke<{
          ok: boolean;
          expeditionId?: string;
          title?: string;
          markdown?: string;
          error?: string;
        }>(IPC_INVOKE.WORK_CANVAS_EXPORT_MD, expeditionId ? { expeditionId } : {}),
      tasksList: () =>
        invoke<{ ok: boolean; tasks?: ScheduledPilotTask[]; error?: string }>(
          IPC_INVOKE.PILOT_TASKS_LIST
        ),
      tasksUpsert: (task) =>
        invoke<{
          ok: boolean;
          task?: ScheduledPilotTask;
          tasks?: ScheduledPilotTask[];
          error?: string;
        }>(IPC_INVOKE.PILOT_TASKS_UPSERT, { task }),
      tasksDelete: (id: string) =>
        invoke<{
          ok: boolean;
          deleted?: boolean;
          deletedId?: string;
          tasks?: ScheduledPilotTask[];
          error?: string;
        }>(IPC_INVOKE.PILOT_TASKS_DELETE, { id }),
      tasksPause: (params: { id: string; paused: boolean }) =>
        invoke<{
          ok: boolean;
          task?: ScheduledPilotTask;
          tasks?: ScheduledPilotTask[];
          error?: string;
        }>(IPC_INVOKE.PILOT_TASKS_PAUSE, params),
    },
    rag: {
      reindex: () =>
        invoke<{
          ok: boolean;
          indexedCount?: number;
          skippedPrivateCount?: number;
          updatedAtUnix?: number;
          error?: string;
        }>(IPC_INVOKE.RAG_REINDEX),
      search: (params: { query: string; limit?: number; workspaceId?: string }) =>
        invoke<{
          ok: boolean;
          query?: string;
          results?: RagQueryResult[];
          indexedCount?: number;
          error?: string;
        }>(IPC_INVOKE.RAG_SEARCH, params),
      clear: () =>
        invoke<{ ok: boolean; cleared?: boolean; error?: string }>(IPC_INVOKE.RAG_CLEAR),
    },
    voice: {
      status: () =>
        invoke<{ ok: boolean; state?: VoiceSessionState; error?: string }>(
          IPC_INVOKE.VOICE_STATUS
        ),
      start: (params?: { modelId?: string; audioWavBase64?: string }) =>
        invoke<{ ok: boolean; state?: VoiceSessionState; error?: string }>(
          IPC_INVOKE.VOICE_START,
          params ?? {}
        ),
      stop: () =>
        invoke<{ ok: boolean; state?: VoiceSessionState; error?: string }>(IPC_INVOKE.VOICE_STOP),
      modelDownload: (params: { modelId: string; verifyOnly?: boolean }) =>
        invoke<{ ok: boolean; installed?: boolean; state?: VoiceSessionState; error?: string }>(
          IPC_INVOKE.VOICE_MODEL_DOWNLOAD,
          params
        ),
    },
    pwa: {
      list: async () => normalizePwaList(await invoke<unknown>(IPC_INVOKE.PWA_LIST)),
      inspectManifest: async (url: string) => {
        const raw = await invoke<unknown>(IPC_INVOKE.PWA_INSPECT_MANIFEST, {
          manifestUrl: url,
          url,
        });
        return parsePwaManifestSummary(raw);
      },
      installApp: async (
        manifestUrlOrSummary: string | PwaManifestSummary,
        workspaceId?: string
      ) => {
        const payload =
          typeof manifestUrlOrSummary === 'string'
            ? { startUrl: manifestUrlOrSummary, url: manifestUrlOrSummary, workspaceId }
            : {
                startUrl: manifestUrlOrSummary.startUrl,
                url: manifestUrlOrSummary.startUrl,
                manifestUrl: manifestUrlOrSummary.manifestUrl,
                name: manifestUrlOrSummary.name,
                workspaceId: workspaceId ?? manifestUrlOrSummary.workspaceId,
              };
        const raw = await invoke<unknown>(IPC_INVOKE.PWA_INSTALL_APP, payload);
        const unwrapped = isRecord(raw) && 'app' in raw ? raw.app : raw;
        const parsed = parsePwaManifestSummary(unwrapped);
        if (!parsed) {
          throw new Error('Invalid PWA install response');
        }
        return parsed;
      },
      launchApp: async (appId: string) =>
        normalizeOkResult(await invoke<unknown>(IPC_INVOKE.PWA_LAUNCH_APP, { appId })),
      removeApp: async (appId: string) =>
        normalizeOkResult(await invoke<unknown>(IPC_INVOKE.PWA_REMOVE_APP, { appId })),
    },
    mods: {
      list: async () => normalizeModsArray(await invoke<unknown>(IPC_INVOKE.MODS_LIST)),
      save: async (mod: AetherModManifest) =>
        normalizeModsArray(await invoke<unknown>(IPC_INVOKE.MODS_SAVE, mod)),
      toggle: async (id: string, enabled: boolean) =>
        normalizeModsArray(await invoke<unknown>(IPC_INVOKE.MODS_TOGGLE, { id, enabled })),
      remove: async (id: string) =>
        normalizeModsArray(await invoke<unknown>(IPC_INVOKE.MODS_REMOVE, id)),
    },
  };
}
