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

export interface TabLike {
  id: string;
  url: string;
  title: string;
  workspaceId: string;
  favicon?: string;
  isLoading?: boolean;
  canGoBack?: boolean;
  canGoForward?: boolean;
  isPinned?: boolean;
  isMuted?: boolean;
  isAudible?: boolean;
  isHibernated?: boolean;
  groupId?: string | null;
  memoryKB?: number;
  cpuPercent?: number;
  lastActiveAt?: number;
  isPrivate?: boolean;
  zoomFactor?: number;
}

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

const SETTINGS_OBJECT_KEYS = [
  'ntpWidgets',
  'resourceLimiter',
  'eco',
  'shield',
  'tunnel',
] as const;

const UNSAFE_OBJECT_KEYS = new Set(['__proto__', 'constructor', 'prototype']);

function stripUnsafeKeys(source: Record<string, unknown>): Record<string, unknown> {
  const clean: Record<string, unknown> = {};
  for (const key of Object.keys(source)) {
    if (UNSAFE_OBJECT_KEYS.has(key)) continue;
    clean[key] = source[key];
  }
  return clean;
}

/**
 * Validates that a settings patch payload is a plain object, strips prototype-pollution
 * keys (`__proto__`, `constructor`, `prototype`), and validates that known nested
 * configuration sections are also plain objects when provided.
 */
export function validateSettingsPatch(raw: unknown): Record<string, unknown> | null {
  if (!isRecord(raw)) return null;
  const sanitized = stripUnsafeKeys(raw);
  for (const key of SETTINGS_OBJECT_KEYS) {
    if (key in sanitized && sanitized[key] !== undefined) {
      if (!isRecord(sanitized[key])) {
        return null;
      }
      sanitized[key] = stripUnsafeKeys(sanitized[key]);
    }
  }
  return sanitized;
}
