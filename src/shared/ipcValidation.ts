import type {
  PwaManifestSummary,
  SplitLayoutPreset,
  SplitPaneSlot,
  SplitViewState,
  Tab,
  TabPinTier,
  TranslateErrorCode,
  TranslatePageStatus,
  TranslateRenderMode,
  TranslateStatePayload,
} from './types';

/**
 * Zero-dependency runtime validators and narrowing helpers for IPC payloads
 * crossing the WebView2 JSON-RPC bridge (`nativeTransport`).
 */

export interface IpcResponseEnvelope {
  t: 'res';
  id: string;
  ok: boolean;
  p?: unknown;
}

export interface IpcEventEnvelope {
  t: 'ev';
  ch: string;
  p?: unknown;
}

export type IpcEnvelope = IpcResponseEnvelope | IpcEventEnvelope;

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function isString(value: unknown): value is string {
  return typeof value === 'string';
}

export function isBoolean(value: unknown): value is boolean {
  return typeof value === 'boolean';
}

export function isFiniteNumber(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value);
}

export function asOptionalString(value: unknown): string | undefined {
  return isString(value) ? value : undefined;
}

export function asNumber(value: unknown, fallback = 0): number {
  return isFiniteNumber(value) ? value : fallback;
}

export function asOptionalNumber(value: unknown): number | undefined {
  return isFiniteNumber(value) ? value : undefined;
}

export function asArray(value: unknown): unknown[];
export function asArray<T>(value: unknown, guard: (item: unknown) => item is T): T[];
export function asArray<T>(value: unknown, guard?: (item: unknown) => item is T): T[] | unknown[] {
  if (!Array.isArray(value)) return [];
  if (!guard) return value;
  return value.filter(guard);
}

export function asArrayOrEmpty<T>(value: T[] | null | undefined): T[] {
  return Array.isArray(value) ? value : [];
}

/**
 * Validates a decoded WebView2 `PostWebMessageAsJson` envelope (`res` or `ev`).
 * Returns `null` for malformed or unrelated payloads.
 */
export function validateIpcEnvelope(raw: unknown): IpcEnvelope | null {
  if (!isRecord(raw)) return null;
  if (raw.t === 'res' && isString(raw.id)) {
    return {
      t: 'res',
      id: raw.id,
      ok: Boolean(raw.ok),
      ...(Object.prototype.hasOwnProperty.call(raw, 'p') ? { p: raw.p } : {}),
    };
  }
  if (raw.t === 'ev' && isString(raw.ch)) {
    return {
      t: 'ev',
      ch: raw.ch,
      ...(Object.prototype.hasOwnProperty.call(raw, 'p') ? { p: raw.p } : {}),
    };
  }
  return null;
}

/**
 * Extracts a human-readable error message from a rejected native IPC payload.
 */
export function extractIpcErrorMessage(payload: unknown, fallback = 'Native IPC error'): string {
  if (isString(payload)) return payload || fallback;
  if (isRecord(payload) && 'message' in payload) {
    const msg = payload.message;
    if (isString(msg)) return msg || fallback;
    if (msg !== undefined && msg !== null) return String(msg) || fallback;
  }
  if (payload !== undefined) {
    try {
      return JSON.stringify(payload) || fallback;
    } catch {
      return fallback;
    }
  }
  return fallback;
}

const VALID_TRANSLATE_MODES = new Set<TranslateRenderMode>(['replace', 'bilingual']);
const VALID_TRANSLATE_STATUSES = new Set<TranslatePageStatus>([
  'idle',
  'translating',
  'translated',
  'partial',
  'error',
  'cancelled',
]);
const VALID_TRANSLATE_ERROR_CODES = new Set<TranslateErrorCode>([
  'blocked-private',
  'blocked-forgetful',
  'unsupported-url',
  'same-language',
  'network',
  'rate-limited',
  'timeout',
  'parse-error',
  'empty-page',
  'too-large',
  'cancelled',
  'preview-unavailable',
  'unknown',
]);

/**
 * Narrows an unknown IPC payload into a typed `TranslateStatePayload` without type assertions.
 */
export function parseTranslateStatePayload(raw: unknown): TranslateStatePayload | null {
  if (!isRecord(raw) || !isString(raw.tabId) || !raw.tabId.trim()) return null;
  const rawMode = asOptionalString(raw.mode);
  const rawStatus = asOptionalString(raw.status);
  const rawErrorCode = asOptionalString(raw.errorCode);
  return {
    tabId: raw.tabId,
    translated: Boolean(raw.translated),
    targetLang: asOptionalString(raw.targetLang) ?? '',
    ...(asOptionalString(raw.sourceLang) !== undefined ? { sourceLang: asOptionalString(raw.sourceLang) } : {}),
    ...(asOptionalString(raw.detectedSourceLang) !== undefined
      ? { detectedSourceLang: asOptionalString(raw.detectedSourceLang) }
      : {}),
    ...(rawMode && VALID_TRANSLATE_MODES.has(rawMode as TranslateRenderMode)
      ? { mode: rawMode as TranslateRenderMode }
      : {}),
    ...(rawStatus && VALID_TRANSLATE_STATUSES.has(rawStatus as TranslatePageStatus)
      ? { status: rawStatus as TranslatePageStatus }
      : {}),
    ...(asOptionalNumber(raw.count) !== undefined ? { count: asOptionalNumber(raw.count) } : {}),
    ...(asOptionalNumber(raw.totalCount) !== undefined ? { totalCount: asOptionalNumber(raw.totalCount) } : {}),
    ...(asOptionalNumber(raw.skippedCount) !== undefined
      ? { skippedCount: asOptionalNumber(raw.skippedCount) }
      : {}),
    ...(asOptionalString(raw.provider) !== undefined ? { provider: asOptionalString(raw.provider) } : {}),
    ...(rawErrorCode && VALID_TRANSLATE_ERROR_CODES.has(rawErrorCode as TranslateErrorCode)
      ? { errorCode: rawErrorCode as TranslateErrorCode }
      : {}),
    ...(asOptionalString(raw.error) !== undefined ? { error: asOptionalString(raw.error) } : {}),
    ...(asOptionalString(raw.url) !== undefined ? { url: asOptionalString(raw.url) } : {}),
    ...(asOptionalString(raw.requestId) !== undefined ? { requestId: asOptionalString(raw.requestId) } : {}),
    ...(asOptionalNumber(raw.revision) !== undefined ? { revision: asOptionalNumber(raw.revision) } : {}),
  };
}

/**
 * Validates and narrows an unwrapped `PwaManifestSummary` IPC payload.
 * Rejects `{ validUrl: true }` wrappers or incomplete objects.
 */
export function parsePwaManifestSummary(raw: unknown): PwaManifestSummary | null {
  if (!isRecord(raw)) return null;
  const appId = asOptionalString(raw.appId);
  const manifestUrl = asOptionalString(raw.manifestUrl);
  const startUrl = asOptionalString(raw.startUrl);
  const scope = asOptionalString(raw.scope);
  const name = asOptionalString(raw.name);
  const display = asOptionalString(raw.display);
  const workspaceId = asOptionalString(raw.workspaceId);
  if (!appId || !manifestUrl || !startUrl || !name || !workspaceId) {
    return null;
  }
  return {
    appId,
    manifestUrl,
    startUrl,
    scope: scope ?? startUrl,
    name,
    ...(asOptionalString(raw.shortName) !== undefined ? { shortName: asOptionalString(raw.shortName) } : {}),
    display: display ?? 'standalone',
    windowControlsOverlay: Boolean(raw.windowControlsOverlay),
    ...(asOptionalString(raw.themeColor) !== undefined ? { themeColor: asOptionalString(raw.themeColor) } : {}),
    ...(asOptionalString(raw.backgroundColor) !== undefined
      ? { backgroundColor: asOptionalString(raw.backgroundColor) }
      : {}),
    ...(asOptionalString(raw.iconUrl) !== undefined ? { iconUrl: asOptionalString(raw.iconUrl) } : {}),
    workspaceId,
    ...(asOptionalNumber(raw.installedAt) !== undefined ? { installedAt: asOptionalNumber(raw.installedAt) } : {}),
  };
}

const VALID_PIN_TIERS = new Set<TabPinTier>(['none', 'workspace', 'essential']);

/**
 * Narrows an unknown IPC payload into a typed `Tab` object without unsafe assertions.
 */
export function parseTabPayload(raw: unknown): Tab | null {
  if (!isRecord(raw)) return null;
  const id = asOptionalString(raw.id);
  const url = asOptionalString(raw.url);
  const workspaceId = asOptionalString(raw.workspaceId);
  if (!id || !url || !workspaceId) return null;
  const rawPinTier = asOptionalString(raw.pinTier);
  return {
    id,
    url,
    title: asOptionalString(raw.title) ?? '',
    favicon: asOptionalString(raw.favicon) ?? '',
    isLoading: Boolean(raw.isLoading),
    canGoBack: Boolean(raw.canGoBack),
    canGoForward: Boolean(raw.canGoForward),
    isPinned: Boolean(raw.isPinned),
    isMuted: Boolean(raw.isMuted),
    isAudible: Boolean(raw.isAudible),
    isHibernated: Boolean(raw.isHibernated),
    groupId: raw.groupId === null ? null : (asOptionalString(raw.groupId) ?? null),
    workspaceId,
    memoryKB: asNumber(raw.memoryKB, 0),
    cpuPercent: asNumber(raw.cpuPercent, 0),
    lastActiveAt: asNumber(raw.lastActiveAt, 0),
    isPrivate: Boolean(raw.isPrivate),
    zoomFactor: asNumber(raw.zoomFactor, 1),
    ...(asOptionalNumber(raw.scrollY) !== undefined ? { scrollY: asOptionalNumber(raw.scrollY) } : {}),
    ...(asOptionalNumber(raw.blockedCount) !== undefined
      ? { blockedCount: asOptionalNumber(raw.blockedCount) }
      : {}),
    ...(raw.parentTabId === null || isString(raw.parentTabId) ? { parentTabId: raw.parentTabId } : {}),
    ...(raw.islandId === null || isString(raw.islandId) ? { islandId: raw.islandId } : {}),
    ...(isBoolean(raw.isSuspended) ? { isSuspended: raw.isSuspended } : {}),
    ...(isBoolean(raw.mediaPaused) ? { mediaPaused: raw.mediaPaused } : {}),
    ...(isBoolean(raw.isPip) ? { isPip: raw.isPip } : {}),
    ...(asOptionalString(raw.thumbnailUrl) !== undefined
      ? { thumbnailUrl: asOptionalString(raw.thumbnailUrl) }
      : {}),
    ...(rawPinTier && VALID_PIN_TIERS.has(rawPinTier as TabPinTier)
      ? { pinTier: rawPinTier as TabPinTier }
      : {}),
    ...(raw.essentialContainerId === null || isString(raw.essentialContainerId)
      ? { essentialContainerId: raw.essentialContainerId }
      : {}),
    ...(raw.folderId === null || isString(raw.folderId) ? { folderId: raw.folderId } : {}),
    ...(asOptionalNumber(raw.lastTouchedAt) !== undefined
      ? { lastTouchedAt: asOptionalNumber(raw.lastTouchedAt) }
      : {}),
  };
}

const VALID_SPLIT_LAYOUTS = new Set<SplitLayoutPreset>([
  'cols-2',
  'rows-2',
  'cols-3',
  'rows-3',
  'main-left-3',
  'main-top-3',
  'grid-4',
]);

/**
 * Narrows an unknown IPC payload into a typed `SplitViewState`.
 */
export function parseSplitViewState(raw: unknown): SplitViewState | null {
  if (!isRecord(raw)) return null;
  const rawLayout = asOptionalString(raw.layout);
  const activePane = raw.activePane === 'right' ? 'right' : 'left';
  let panes: SplitPaneSlot[] | undefined;
  if (Array.isArray(raw.panes)) {
    panes = raw.panes
      .filter(isRecord)
      .map((slot) => ({
        tabId: slot.tabId === null ? null : (asOptionalString(slot.tabId) ?? null),
        workspaceId: slot.workspaceId === null ? null : (asOptionalString(slot.workspaceId) ?? null),
      }));
  }
  return {
    enabled: Boolean(raw.enabled),
    leftTabId: raw.leftTabId === null ? null : (asOptionalString(raw.leftTabId) ?? null),
    rightTabId: raw.rightTabId === null ? null : (asOptionalString(raw.rightTabId) ?? null),
    activePane,
    ratio: asNumber(raw.ratio, 0.5),
    ...(rawLayout && VALID_SPLIT_LAYOUTS.has(rawLayout as SplitLayoutPreset)
      ? { layout: rawLayout as SplitLayoutPreset }
      : {}),
    ...(panes !== undefined ? { panes } : {}),
    ...(asOptionalNumber(raw.activePaneIndex) !== undefined
      ? { activePaneIndex: asOptionalNumber(raw.activePaneIndex) }
      : {}),
    ...(asOptionalNumber(raw.secondaryRatio) !== undefined
      ? { secondaryRatio: asOptionalNumber(raw.secondaryRatio) }
      : {}),
    ...(asOptionalNumber(raw.crossRatio) !== undefined
      ? { crossRatio: asOptionalNumber(raw.crossRatio) }
      : {}),
  };
}
