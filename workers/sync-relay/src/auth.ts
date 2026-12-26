/**
 * Shared Worker environment types, crypto/HTTP primitives, R2 deletion queue helpers,
 * and fail-closed namespace authorization.
 */

export interface Env {
  SYNC_BUCKET: R2Bucket;
  SYNC_DB: D1Database;
  SYNC_HMAC_PEPPER?: string;
  SYNC_CAPABILITY_SECRET?: string;
  PAIR_TTL_SECS?: string;
  PAIR_MAX_ATTEMPTS?: string;
  MAX_PAIR_MSG_BYTES?: string;
  MAX_ACTIVE_PAIR_ROOMS?: string;
  PAIR_CREATE_RATE_WINDOW_SECS?: string;
  PAIR_CREATE_RATE_LIMIT?: string;
  PAIR_CREATE_PER_IP_LIMIT?: string;
  PAIR_OPS_PER_IP_LIMIT?: string;
  MAX_DELTA_BYTES?: string;
  MAX_CHECKPOINT_BYTES?: string;
  MAX_PULL_RAW_BYTES?: string;
  MAX_NS_DELTAS?: string;
  MAX_NS_BYTES?: string;
  NS_RATE_PER_IP_LIMIT?: string;
  NS_RATE_WINDOW_SECS?: string;
  MAX_SEND_TAB_BYTES?: string;
  MAX_SEND_TAB_INBOX?: string;
  MAX_OPEN_NAMESPACES?: string;
  OPEN_NAMESPACE_IDLE_TTL_SECS?: string;
}

export const SAFE_SEGMENT_RE = /^[A-Za-z0-9_-]{4,128}$/;
const WINDOWS_RESERVED_SEGMENTS = new Set([
  "CON",
  "PRN",
  "AUX",
  "NUL",
  "CLOCK$",
  "CONIN$",
  "CONOUT$",
  "COM0",
  "COM1",
  "COM2",
  "COM3",
  "COM4",
  "COM5",
  "COM6",
  "COM7",
  "COM8",
  "COM9",
  "LPT0",
  "LPT1",
  "LPT2",
  "LPT3",
  "LPT4",
  "LPT5",
  "LPT6",
  "LPT7",
  "LPT8",
  "LPT9",
]);

export function isWindowsReservedSegment(seg: string): boolean {
  const base = seg.split(".")[0] ?? seg;
  return WINDOWS_RESERVED_SEGMENTS.has(base.toUpperCase());
}

export function isValidRelaySegment(seg: string): boolean {
  return SAFE_SEGMENT_RE.test(seg) && !isWindowsReservedSegment(seg);
}

export const DEFAULT_PAIR_TTL_SECS = 180;
export const DEFAULT_PAIR_MAX_ATTEMPTS = 3;
export const DEFAULT_MAX_PAIR_MSG_BYTES = 16 * 1024;
export const DEFAULT_MAX_ACTIVE_PAIR_ROOMS = 1000;
export const DEFAULT_PAIR_CREATE_RATE_WINDOW_SECS = 60;
export const DEFAULT_PAIR_CREATE_RATE_LIMIT = 120;
export const DEFAULT_PAIR_CREATE_PER_IP_LIMIT = 20;
export const DEFAULT_PAIR_OPS_PER_IP_LIMIT = 120;
export const MAX_PAIR_ROOM_MESSAGES = 16;
export const DEFAULT_MAX_DELTA_BYTES = 4 * 1024 * 1024;
export const DEFAULT_MAX_CHECKPOINT_BYTES = 32 * 1024 * 1024;
export const DEFAULT_MAX_PULL_RAW_BYTES = 8 * 1024 * 1024;
export const DEFAULT_MAX_NS_DELTAS = 10_000;
export const DEFAULT_MAX_NS_BYTES = 64 * 1024 * 1024;
export const DEFAULT_NS_RATE_PER_IP_LIMIT = 300;
export const DEFAULT_NS_RATE_WINDOW_SECS = 60;
export const DEFAULT_MAX_SEND_TAB_BYTES = 64 * 1024;
export const DEFAULT_MAX_SEND_TAB_INBOX = 100;
export const BROADCAST_SEND_TAB_TTL_MS = 7 * 24 * 60 * 60 * 1000;
export const DEFAULT_MAX_OPEN_NAMESPACES = 1000;
export const DEFAULT_OPEN_NAMESPACE_IDLE_TTL_SECS = 30 * 24 * 60 * 60;
export const NAMESPACE_TOUCH_INTERVAL_MS = 60 * 60 * 1000;
export const OPEN_NAMESPACE_EVICT_BATCH = 16;
export const R2_DELETE_BATCH_SIZE = 500;
export const MAX_PAIR_RATE_LIMIT_ROWS = 4096;
export const MAX_NS_RATE_LIMIT_ROWS = 4096;
export const PENDING_R2_DELETE_SWEEP_BATCH = 32;
export const CHECKPOINT_DELETE_GRACE_MS = 60_000;
export const MAX_DELTAS_PER_PULL = 500;
export const DEFAULT_DELTAS_PER_PULL = 100;
export const MISSING_R2_KEY_SENTINEL = "__MISSING__";
export const STALE_SEQ_GAP_GRACE_MS = 60_000;

export interface PairingRoomRow {
  room_id: string;
  token_hmac: string;
  failed_attempts: number;
  max_attempts: number;
  created_at_ms: number;
  expires_at_ms: number;
  locked: number;
}

export interface NamespaceRow {
  namespace_id: string;
  auth_hmac: string;
  head_seq: number;
  compacted_before_seq: number;
  checkpoint_etag: string | null;
  checkpoint_r2_key: string | null;
  checkpoint_bytes: number;
  checkpoint_updated_at_ms: number | null;
  send_tab_head_seq: number;
  updated_at_ms: number;
}

export interface SendTabRow {
  seq: number;
  item_id: string;
  target_device_id: string | null;
  payload_json: string;
  created_at_ms: number;
}

export interface DeltaRow {
  seq: number;
  r2_key: string;
  sha256_hex: string;
  byte_len: number;
  created_at_ms: number;
}

export function jsonResponse(
  status: number,
  body: unknown,
  extraHeaders?: Record<string, string>,
): Response {
  const headers = new Headers({
    "Content-Type": "application/json; charset=utf-8",
    "Cache-Control": "no-store",
    "X-Content-Type-Options": "nosniff",
  });
  if (extraHeaders) {
    for (const [k, v] of Object.entries(extraHeaders)) {
      headers.set(k, v);
    }
  }
  return new Response(JSON.stringify(body), { status, headers });
}

export function parsePositiveInt(raw: string | undefined, fallback: number): number {
  if (!raw) return fallback;
  const n = Number.parseInt(raw, 10);
  return Number.isFinite(n) && n > 0 ? n : fallback;
}

export function encodeBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    const slice = bytes.subarray(i, Math.min(i + chunk, bytes.length));
    binary += String.fromCharCode(...slice);
  }
  return btoa(binary);
}

export function decodeBase64(b64: string): Uint8Array {
  const binary = atob(b64);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    out[i] = binary.charCodeAt(i);
  }
  return out;
}

export function toArrayBuffer(bytes: Uint8Array): ArrayBuffer {
  if (
    bytes.buffer instanceof ArrayBuffer &&
    bytes.byteOffset === 0 &&
    bytes.byteLength === bytes.buffer.byteLength
  ) {
    return bytes.buffer;
  }
  const copy = new Uint8Array(bytes.byteLength);
  copy.set(bytes);
  return copy.buffer;
}

export function toHex(bytes: ArrayBuffer | Uint8Array): string {
  const arr = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  let out = "";
  for (let i = 0; i < arr.length; i++) {
    const b = arr[i];
    if (b !== undefined) {
      out += b.toString(16).padStart(2, "0");
    }
  }
  return out;
}

export function generateRoomToken(): string {
  const bytes = new Uint8Array(32);
  crypto.getRandomValues(bytes);
  return toHex(bytes);
}

export function generateRoomId(): string {
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  return toHex(bytes);
}

export class ServerMisconfiguredError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "ServerMisconfiguredError";
  }
}

export function requireHmacPepper(env: Env): string {
  const pepper = env.SYNC_HMAC_PEPPER?.trim() ?? "";
  if (pepper.length === 0) {
    throw new ServerMisconfiguredError(
      "Server misconfigured: SYNC_HMAC_PEPPER secret is required",
    );
  }
  return pepper;
}

export async function hmacSha256Bytes(keyRaw: string, msg: string): Promise<Uint8Array> {
  if (keyRaw.trim().length === 0) {
    throw new ServerMisconfiguredError(
      "Server misconfigured: SYNC_HMAC_PEPPER secret is required",
    );
  }
  const enc = new TextEncoder();
  const keyBytes = enc.encode(keyRaw);
  const cryptoKey = await crypto.subtle.importKey(
    "raw",
    toArrayBuffer(keyBytes),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );
  const sig = await crypto.subtle.sign("HMAC", cryptoKey, toArrayBuffer(enc.encode(msg)));
  return new Uint8Array(sig);
}

export async function hmacSha256Hex(keyRaw: string, msg: string): Promise<string> {
  return toHex(await hmacSha256Bytes(keyRaw, msg));
}

export async function sha256Hex(bytes: Uint8Array): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", toArrayBuffer(bytes));
  return toHex(digest);
}

export function constantTimeEqualStrings(a: string, b: string): boolean {
  const enc = new TextEncoder();
  const aBytes = enc.encode(a);
  const bBytes = enc.encode(b);
  if (aBytes.length !== bBytes.length) {
    return false;
  }
  let diff = 0;
  for (let i = 0; i < aBytes.length; i++) {
    diff |= (aBytes[i] ?? 0) ^ (bBytes[i] ?? 0);
  }
  return diff === 0;
}

export async function readBoundedBody(
  request: Request,
  maxBytes: number,
): Promise<Uint8Array | null> {
  const lenHeader = request.headers.get("Content-Length");
  if (lenHeader !== null) {
    const parsed = Number.parseInt(lenHeader, 10);
    if (Number.isFinite(parsed) && parsed > maxBytes) {
      return null;
    }
  }
  if (!request.body) {
    return new Uint8Array(0);
  }
  const reader = request.body.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;
  while (true) {
    const { done, value } = await reader.read();
    if (done) break;
    if (value) {
      total += value.byteLength;
      if (total > maxBytes) {
        await reader.cancel();
        return null;
      }
      chunks.push(value);
    }
  }
  const out = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    out.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return out;
}

export function extractBearerToken(request: Request): string | null {
  const auth = request.headers.get("Authorization");
  if (!auth) return null;
  const trimmed = auth.trim();
  if (!trimmed.toLowerCase().startsWith("bearer ")) return null;
  const token = trimmed.slice(7).trim();
  return token.length > 0 && token.length <= 512 ? token : null;
}

export async function deleteR2KeysInBatches(bucket: R2Bucket, keys: string[]): Promise<string[]> {
  const realKeys = keys.filter((k) => k && k !== MISSING_R2_KEY_SENTINEL);
  const failed: string[] = [];
  for (let i = 0; i < realKeys.length; i += R2_DELETE_BATCH_SIZE) {
    const batch = realKeys.slice(i, i + R2_DELETE_BATCH_SIZE);
    if (batch.length > 0) {
      try {
        await bucket.delete(batch);
      } catch (err) {
        console.error("[sync-relay] failed to delete R2 batch", {
          count: batch.length,
          keys: batch,
          err,
        });
        failed.push(...batch);
      }
    }
  }
  return failed;
}

/**
 * Enqueues R2 object keys into `pending_r2_deletes`.
 * `eligibleAtMs` stores the earliest timestamp when `sweepPendingR2Deletes` may delete the key
 * (use `nowMs` for immediate retry of failed deletes, or `nowMs + CHECKPOINT_DELETE_GRACE_MS`
 * for delayed retirement of superseded checkpoints).
 */
export async function enqueuePendingR2Deletes(
  env: Env,
  keys: string[],
  eligibleAtMs: number,
): Promise<void> {
  const realKeys = [...new Set(keys.filter((k) => k && k !== MISSING_R2_KEY_SENTINEL))];
  for (const key of realKeys) {
    await env.SYNC_DB.prepare(
      `INSERT INTO pending_r2_deletes (r2_key, failed_at_ms, attempts)
       VALUES (?, ?, 1)
       ON CONFLICT(r2_key) DO UPDATE SET
         failed_at_ms = excluded.failed_at_ms,
         attempts = attempts + 1`,
    )
      .bind(key, eligibleAtMs)
      .run()
      .catch((err) => {
        console.error("[sync-relay] failed to record pending R2 delete retry", { key, err });
      });
  }
}

export async function sweepPendingR2Deletes(
  env: Env,
  nowMs: number,
  maxBatch = PENDING_R2_DELETE_SWEEP_BATCH,
): Promise<number> {
  let rows: Array<{ r2_key: string }> = [];
  try {
    const res = await env.SYNC_DB.prepare(
      "SELECT r2_key FROM pending_r2_deletes WHERE failed_at_ms <= ? ORDER BY failed_at_ms ASC LIMIT ?",
    )
      .bind(nowMs, maxBatch)
      .all<{ r2_key: string }>();
    rows = res.results ?? [];
  } catch {
    return 0;
  }
  if (rows.length === 0) return 0;

  const keys = rows.map((r) => r.r2_key);
  const failedSet = new Set(await deleteR2KeysInBatches(env.SYNC_BUCKET, keys));
  let swept = 0;
  for (const key of keys) {
    if (failedSet.has(key)) {
      await env.SYNC_DB.prepare(
        "UPDATE pending_r2_deletes SET failed_at_ms = ?, attempts = attempts + 1 WHERE r2_key = ?",
      )
        .bind(nowMs, key)
        .run()
        .catch(() => undefined);
    } else {
      await env.SYNC_DB.prepare("DELETE FROM pending_r2_deletes WHERE r2_key = ?")
        .bind(key)
        .run()
        .catch(() => undefined);
      swept++;
    }
  }
  return swept;
}

export async function evictIdleOpenNamespaces(
  env: Env,
  nowMs: number,
  maxToEvict: number,
): Promise<number> {
  const idleTtlSecs = parsePositiveInt(
    env.OPEN_NAMESPACE_IDLE_TTL_SECS,
    DEFAULT_OPEN_NAMESPACE_IDLE_TTL_SECS,
  );
  const cutoffMs = nowMs - idleTtlSecs * 1000;
  const { results: stale } = await env.SYNC_DB.prepare(
    `SELECT namespace_id, checkpoint_etag, checkpoint_r2_key
     FROM namespaces
     WHERE updated_at_ms <= ?
     ORDER BY updated_at_ms ASC
     LIMIT ?`,
  )
    .bind(cutoffMs, maxToEvict)
    .all<{
      namespace_id: string;
      checkpoint_etag: string | null;
      checkpoint_r2_key: string | null;
    }>();

  let evicted = 0;
  for (const row of stale) {
    const { results: deltaRows } = await env.SYNC_DB.prepare(
      "SELECT r2_key FROM sync_deltas WHERE namespace_id = ?",
    )
      .bind(row.namespace_id)
      .all<{ r2_key: string }>();

    const delNs = await env.SYNC_DB.prepare(
      "DELETE FROM namespaces WHERE namespace_id = ? AND updated_at_ms <= ?",
    )
      .bind(row.namespace_id, cutoffMs)
      .run();
    if ((delNs.meta?.changes ?? 0) === 0) {
      continue;
    }
    evicted++;

    const r2Keys: string[] = deltaRows.map((d) => d.r2_key);
    if (row.checkpoint_r2_key) {
      r2Keys.push(row.checkpoint_r2_key);
    } else if (row.checkpoint_etag) {
      r2Keys.push(`namespaces/${row.namespace_id}/checkpoint.bin`);
    }
    if (r2Keys.length > 0) {
      const failedKeys = await deleteR2KeysInBatches(env.SYNC_BUCKET, r2Keys);
      if (failedKeys.length > 0) {
        console.error(
          "[sync-relay] orphan R2 objects queued for retry after namespace eviction",
          {
            namespaceId: row.namespace_id,
            failedCount: failedKeys.length,
          },
        );
        await enqueuePendingR2Deletes(env, failedKeys, nowMs);
      }
    }
    if (deltaRows.length > 0) {
      await env.SYNC_DB.prepare("DELETE FROM sync_deltas WHERE namespace_id = ?")
        .bind(row.namespace_id)
        .run()
        .catch(() => undefined);
    }
    await env.SYNC_DB.prepare("DELETE FROM send_tab_inbox WHERE namespace_id = ?")
      .bind(row.namespace_id)
      .run()
      .catch(() => undefined);
  }
  await sweepPendingR2Deletes(env, nowMs);
  return evicted;
}

/**
 * Read-only pre-authorization check executed BEFORE buffering bodies or performing D1 writes.
 */
export async function preAuthorizeNamespace(
  env: Env,
  ns: string,
  token: string,
  allowCreate: boolean,
  nowMs: number,
): Promise<
  | { ok: true; row: NamespaceRow | null; presentedMac: string; hasCapSecret: boolean }
  | { ok: false; response: Response }
> {
  const pepper = requireHmacPepper(env);
  const capSecret = env.SYNC_CAPABILITY_SECRET?.trim() ?? "";
  const hasCapSecret = capSecret.length > 0;
  if (hasCapSecret) {
    const expectedCap = await hmacSha256Hex(capSecret, `aether-sync:v2:cap:${ns}`);
    if (!constantTimeEqualStrings(token, expectedCap)) {
      return {
        ok: false,
        response: jsonResponse(403, { error: "invalid capability bearer token" }),
      };
    }
  }

  const presentedMac = await hmacSha256Hex(pepper, `aether-sync:v2:bearer:${ns}:${token}`);
  const existing = await env.SYNC_DB.prepare(
    "SELECT namespace_id, auth_hmac, head_seq, compacted_before_seq, checkpoint_etag, checkpoint_r2_key, checkpoint_bytes, checkpoint_updated_at_ms, send_tab_head_seq, updated_at_ms FROM namespaces WHERE namespace_id = ?",
  )
    .bind(ns)
    .first<NamespaceRow>();

  if (existing) {
    if (!constantTimeEqualStrings(presentedMac, existing.auth_hmac)) {
      return {
        ok: false,
        response: jsonResponse(403, { error: "invalid bearer credential" }),
      };
    }
    if (nowMs - existing.updated_at_ms >= NAMESPACE_TOUCH_INTERVAL_MS) {
      await env.SYNC_DB.prepare(
        "UPDATE namespaces SET updated_at_ms = ? WHERE namespace_id = ? AND updated_at_ms < ?",
      )
        .bind(nowMs, ns, nowMs)
        .run()
        .catch(() => undefined);
    }
    return { ok: true, row: existing, presentedMac, hasCapSecret };
  }

  if (!allowCreate) {
    return {
      ok: false,
      response: jsonResponse(404, { error: "namespace not found" }),
    };
  }
  return { ok: true, row: null, presentedMac, hasCapSecret };
}

/**
 * Inserts a namespace row ONLY after request body/size/JSON/If-Match/rate-limit checks pass.
 */
export async function ensureNamespaceRow(
  env: Env,
  ns: string,
  presentedMac: string,
  hasCapSecret: boolean,
  existing: NamespaceRow | null,
  nowMs: number,
): Promise<{ ok: true; row: NamespaceRow } | { ok: false; response: Response }> {
  if (existing) {
    return { ok: true, row: existing };
  }

  if (hasCapSecret) {
    await env.SYNC_DB.prepare(
      `INSERT OR IGNORE INTO namespaces (
         namespace_id, auth_hmac, head_seq, compacted_before_seq,
         checkpoint_etag, checkpoint_r2_key, checkpoint_bytes, checkpoint_updated_at_ms,
         send_tab_head_seq, created_at_ms, updated_at_ms
       ) VALUES (?, ?, 0, 0, NULL, NULL, 0, NULL, 0, ?, ?)`,
    )
      .bind(ns, presentedMac, nowMs, nowMs)
      .run();
  } else {
    const maxOpenNamespaces = parsePositiveInt(
      env.MAX_OPEN_NAMESPACES,
      DEFAULT_MAX_OPEN_NAMESPACES,
    );
    const insertOpen = async (): Promise<D1Result> =>
      env.SYNC_DB.prepare(
        `INSERT OR IGNORE INTO namespaces (
           namespace_id, auth_hmac, head_seq, compacted_before_seq,
           checkpoint_etag, checkpoint_r2_key, checkpoint_bytes, checkpoint_updated_at_ms,
           send_tab_head_seq, created_at_ms, updated_at_ms
         )
         SELECT ?, ?, 0, 0, NULL, NULL, 0, NULL, 0, ?, ?
         WHERE (SELECT COUNT(*) FROM namespaces) < ?`,
      )
        .bind(ns, presentedMac, nowMs, nowMs, maxOpenNamespaces)
        .run();

    const firstInsert = await insertOpen();
    if ((firstInsert.meta?.changes ?? 0) === 0) {
      const raced = await env.SYNC_DB.prepare(
        "SELECT 1 AS exists_flag FROM namespaces WHERE namespace_id = ?",
      )
        .bind(ns)
        .first<{ exists_flag: number }>();
      if (!raced) {
        const evicted = await evictIdleOpenNamespaces(env, nowMs, OPEN_NAMESPACE_EVICT_BATCH);
        if (evicted > 0) {
          await insertOpen();
        }
      }
    }
  }

  const created = await env.SYNC_DB.prepare(
    "SELECT namespace_id, auth_hmac, head_seq, compacted_before_seq, checkpoint_etag, checkpoint_r2_key, checkpoint_bytes, checkpoint_updated_at_ms, send_tab_head_seq, updated_at_ms FROM namespaces WHERE namespace_id = ?",
  )
    .bind(ns)
    .first<NamespaceRow>();

  if (!created) {
    return {
      ok: false,
      response: jsonResponse(429, {
        error: "open namespace limit reached; configure SYNC_CAPABILITY_SECRET",
      }),
    };
  }
  if (!constantTimeEqualStrings(presentedMac, created.auth_hmac)) {
    return {
      ok: false,
      response: jsonResponse(403, { error: "invalid bearer credential" }),
    };
  }
  return { ok: true, row: created };
}
