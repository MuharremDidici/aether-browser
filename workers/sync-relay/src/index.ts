/**
 * Aether Sync v2 — Zero-Knowledge Cloudflare Workers + R2 + D1 Relay
 *
 * Implements the full Sync v2 API on Cloudflare Workers Free/Paid tier ($0–$5/mo):
 * - GET  /health
 * - POST /v2/pair/create                   (opaque CSPRNG roomToken capability, 180s TTL, max 3 attempts)
 * - POST /v2/pair/:room_id/msg             (opaque X25519 E2EE pairing mailbox, X-Pairing-Token auth)
 * - GET  /v2/pair/:room_id/msg             (X-Pairing-Token auth)
 * - DELETE /v2/pair/:room_id               (consume/delete room, X-Pairing-Token auth)
 * - POST /v2/ns/:ns/deltas                 (HMAC bearer auth w/ constant-time compare)
 * - GET  /v2/ns/:ns/deltas?since_seq=N
 * - PUT  /v2/ns/:ns/checkpoint             (ETag If-Match CAS + delta pruning)
 * - GET  /v2/ns/:ns/checkpoint
 * - POST /v2/ns/:ns/send-tab               (Send-Tab continuity inbox)
 * - GET  /v2/ns/:ns/send-tab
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

const SAFE_SEGMENT_RE = /^[A-Za-z0-9_-]{4,128}$/;
const DEFAULT_PAIR_TTL_SECS = 180;
const DEFAULT_PAIR_MAX_ATTEMPTS = 3;
const DEFAULT_MAX_PAIR_MSG_BYTES = 16 * 1024;
const DEFAULT_MAX_ACTIVE_PAIR_ROOMS = 1000;
const DEFAULT_PAIR_CREATE_RATE_WINDOW_SECS = 60;
const DEFAULT_PAIR_CREATE_RATE_LIMIT = 120;
const DEFAULT_PAIR_CREATE_PER_IP_LIMIT = 20;
const MAX_PAIR_ROOM_MESSAGES = 16;
const DEFAULT_MAX_DELTA_BYTES = 4 * 1024 * 1024;
const DEFAULT_MAX_CHECKPOINT_BYTES = 32 * 1024 * 1024;
const DEFAULT_MAX_PULL_RAW_BYTES = 8 * 1024 * 1024;
const DEFAULT_MAX_NS_DELTAS = 10_000;
const DEFAULT_MAX_NS_BYTES = 64 * 1024 * 1024;
const DEFAULT_NS_RATE_PER_IP_LIMIT = 300;
const DEFAULT_NS_RATE_WINDOW_SECS = 60;
const DEFAULT_MAX_SEND_TAB_BYTES = 64 * 1024;
const DEFAULT_MAX_SEND_TAB_INBOX = 100;
const BROADCAST_SEND_TAB_TTL_MS = 7 * 24 * 60 * 60 * 1000;
const DEFAULT_MAX_OPEN_NAMESPACES = 1000;
const DEFAULT_OPEN_NAMESPACE_IDLE_TTL_SECS = 30 * 24 * 60 * 60;
const NAMESPACE_TOUCH_INTERVAL_MS = 60 * 60 * 1000;
const OPEN_NAMESPACE_EVICT_BATCH = 16;
const R2_DELETE_BATCH_SIZE = 500;
const MAX_PAIR_RATE_LIMIT_ROWS = 4096;
const PENDING_R2_DELETE_SWEEP_BATCH = 32;
const MAX_DELTAS_PER_PULL = 500;
const DEFAULT_DELTAS_PER_PULL = 100;
const MISSING_R2_KEY_SENTINEL = "__MISSING__";
const STALE_SEQ_GAP_GRACE_MS = 60_000;

interface PairingRoomRow {
  room_id: string;
  token_hmac: string;
  failed_attempts: number;
  max_attempts: number;
  created_at_ms: number;
  expires_at_ms: number;
  locked: number;
}

interface NamespaceRow {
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

interface SendTabRow {
  seq: number;
  item_id: string;
  target_device_id: string | null;
  payload_json: string;
  created_at_ms: number;
}

interface DeltaRow {
  seq: number;
  r2_key: string;
  sha256_hex: string;
  byte_len: number;
  created_at_ms: number;
}

function jsonResponse(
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

function parsePositiveInt(raw: string | undefined, fallback: number): number {
  if (!raw) return fallback;
  const n = Number.parseInt(raw, 10);
  return Number.isFinite(n) && n > 0 ? n : fallback;
}

function encodeBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    const slice = bytes.subarray(i, Math.min(i + chunk, bytes.length));
    binary += String.fromCharCode(...slice);
  }
  return btoa(binary);
}

function decodeBase64(b64: string): Uint8Array {
  const binary = atob(b64);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    out[i] = binary.charCodeAt(i);
  }
  return out;
}

function toArrayBuffer(bytes: Uint8Array): ArrayBuffer {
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

function toHex(bytes: ArrayBuffer | Uint8Array): string {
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

function generateRoomToken(): string {
  const bytes = new Uint8Array(32);
  crypto.getRandomValues(bytes);
  return toHex(bytes);
}

function generateRoomId(): string {
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  return toHex(bytes);
}

class ServerMisconfiguredError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "ServerMisconfiguredError";
  }
}

function requireHmacPepper(env: Env): string {
  const pepper = env.SYNC_HMAC_PEPPER?.trim() ?? "";
  if (pepper.length === 0) {
    throw new ServerMisconfiguredError(
      "Server misconfigured: SYNC_HMAC_PEPPER secret is required",
    );
  }
  return pepper;
}

async function hmacSha256Bytes(keyRaw: string, msg: string): Promise<Uint8Array> {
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

async function hmacSha256Hex(keyRaw: string, msg: string): Promise<string> {
  return toHex(await hmacSha256Bytes(keyRaw, msg));
}

async function sha256Hex(bytes: Uint8Array): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", toArrayBuffer(bytes));
  return toHex(digest);
}

function constantTimeEqualStrings(a: string, b: string): boolean {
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

async function readBoundedBody(request: Request, maxBytes: number): Promise<Uint8Array | null> {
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

function extractBearerToken(request: Request): string | null {
  const auth = request.headers.get("Authorization");
  if (!auth) return null;
  const trimmed = auth.trim();
  if (!trimmed.toLowerCase().startsWith("bearer ")) return null;
  const token = trimmed.slice(7).trim();
  return token.length > 0 && token.length <= 512 ? token : null;
}

async function deleteR2KeysInBatches(bucket: R2Bucket, keys: string[]): Promise<string[]> {
  const realKeys = keys.filter((k) => k && k !== MISSING_R2_KEY_SENTINEL);
  const failed: string[] = [];
  for (let i = 0; i < realKeys.length; i += R2_DELETE_BATCH_SIZE) {
    const batch = realKeys.slice(i, i + R2_DELETE_BATCH_SIZE);
    if (batch.length > 0) {
      try {
        await bucket.delete(batch);
      } catch (err) {
        console.error("[sync-relay] failed to delete R2 batch", { count: batch.length, keys: batch, err });
        failed.push(...batch);
      }
    }
  }
  return failed;
}

async function enqueuePendingR2Deletes(
  env: Env,
  keys: string[],
  nowMs: number,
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
      .bind(key, nowMs)
      .run()
      .catch((err) => {
        console.error("[sync-relay] failed to record pending R2 delete retry", { key, err });
      });
  }
}

async function sweepPendingR2Deletes(
  env: Env,
  nowMs: number,
  maxBatch = PENDING_R2_DELETE_SWEEP_BATCH,
): Promise<number> {
  let rows: Array<{ r2_key: string }> = [];
  try {
    const res = await env.SYNC_DB.prepare(
      "SELECT r2_key FROM pending_r2_deletes ORDER BY failed_at_ms ASC LIMIT ?",
    )
      .bind(maxBatch)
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

async function evictIdleOpenNamespaces(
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
    // Snapshot delta R2 keys before deleting the namespace row (ON DELETE CASCADE removes child rows).
    const { results: deltaRows } = await env.SYNC_DB.prepare(
      "SELECT r2_key FROM sync_deltas WHERE namespace_id = ?",
    )
      .bind(row.namespace_id)
      .all<{ r2_key: string }>();

    // Atomically delete only if the namespace is still idle (prevents evicting a newly active namespace).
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
        console.error("[sync-relay] orphan R2 objects queued for retry after namespace eviction", {
          namespaceId: row.namespace_id,
          failedCount: failedKeys.length,
        });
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

async function checkScopedRateLimitD1(
  env: Env,
  pepper: string,
  bucketId: string,
  windowSecs: number,
  limit: number,
  nowMs: number,
): Promise<{ allowed: true } | { allowed: false; retryAfterSecs: number }> {
  const windowMs = windowSecs * 1000;
  const cutoffMs = nowMs - windowMs;
  const keyHash = await hmacSha256Hex(pepper, bucketId);

  // Prune rows strictly older than the longest configured window (with a 1h floor).
  const maxActiveWindowMs = Math.max(
    windowMs,
    parsePositiveInt(env.PAIR_CREATE_RATE_WINDOW_SECS, DEFAULT_PAIR_CREATE_RATE_WINDOW_SECS) * 1000,
    parsePositiveInt(env.NS_RATE_WINDOW_SECS, DEFAULT_NS_RATE_WINDOW_SECS) * 1000,
    60 * 60 * 1000,
  );
  await env.SYNC_DB.prepare("DELETE FROM pair_rate_limits WHERE window_start_ms <= ?")
    .bind(nowMs - maxActiveWindowMs)
    .run()
    .catch(() => undefined);

  // First try updating an existing row atomically if its window reset or count < limit.
  const updated = await env.SYNC_DB.prepare(
    `UPDATE pair_rate_limits
     SET count = CASE WHEN window_start_ms <= ? THEN 1 ELSE count + 1 END,
         window_start_ms = CASE WHEN window_start_ms <= ? THEN ? ELSE window_start_ms END
     WHERE ip_hash = ? AND (window_start_ms <= ? OR count < ?)`,
  )
    .bind(cutoffMs, cutoffMs, nowMs, keyHash, cutoffMs, limit)
    .run();

  if (updated.meta && (updated.meta.changes ?? 0) > 0) {
    return { allowed: true };
  }

  const existing = await env.SYNC_DB.prepare(
    "SELECT 1 AS hit FROM pair_rate_limits WHERE ip_hash = ?",
  )
    .bind(keyHash)
    .first<{ hit: number }>();
  if (existing) {
    return { allowed: false, retryAfterSecs: windowSecs };
  }

  // Enforce hard row cap on pair_rate_limits so spoofed IP churn cannot grow D1 unboundedly.
  const inserted = await env.SYNC_DB.prepare(
    `INSERT OR IGNORE INTO pair_rate_limits (ip_hash, window_start_ms, count)
     SELECT ?, ?, 1
     WHERE (SELECT COUNT(*) FROM pair_rate_limits) < ?`,
  )
    .bind(keyHash, nowMs, MAX_PAIR_RATE_LIMIT_ROWS)
    .run();

  if (!inserted.meta || (inserted.meta.changes ?? 0) === 0) {
    return { allowed: false, retryAfterSecs: windowSecs };
  }
  return { allowed: true };
}

async function checkPairCreateIpRateLimitD1(
  request: Request,
  env: Env,
  pepper: string,
  nowMs: number,
): Promise<{ allowed: true } | { allowed: false; retryAfterSecs: number }> {
  const windowSecs = parsePositiveInt(
    env.PAIR_CREATE_RATE_WINDOW_SECS,
    DEFAULT_PAIR_CREATE_RATE_WINDOW_SECS,
  );
  const globalLimit = parsePositiveInt(
    env.PAIR_CREATE_RATE_LIMIT,
    DEFAULT_PAIR_CREATE_RATE_LIMIT,
  );
  const perIpLimit = parsePositiveInt(
    env.PAIR_CREATE_PER_IP_LIMIT,
    DEFAULT_PAIR_CREATE_PER_IP_LIMIT,
  );

  // Enforce global PAIR_CREATE_RATE_LIMIT across all callers.
  const globalCheck = await checkScopedRateLimitD1(
    env,
    pepper,
    "aether-sync:v2:pair-global",
    windowSecs,
    globalLimit,
    nowMs,
  );
  if (!globalCheck.allowed) {
    return globalCheck;
  }

  // Trust only Cloudflare edge-injected CF-Connecting-IP (never client-spoofable X-Forwarded-For),
  // and avoid collapsing non-CF proxy callers into a tiny 20-request "anonymous" bucket.
  const cfIp = request.headers.get("CF-Connecting-IP")?.trim() ?? "";
  if (cfIp.length > 0) {
    return checkScopedRateLimitD1(
      env,
      pepper,
      `aether-sync:v2:pair-ip:${cfIp}`,
      windowSecs,
      perIpLimit,
      nowMs,
    );
  }
  return checkScopedRateLimitD1(
    env,
    pepper,
    "aether-sync:v2:pair-ip-missing",
    windowSecs,
    Math.max(perIpLimit, globalLimit),
    nowMs,
  );
}

async function checkNsIpRateLimitD1(
  request: Request,
  env: Env,
  nowMs: number,
): Promise<{ allowed: true } | { allowed: false; retryAfterSecs: number }> {
  const pepper = requireHmacPepper(env);
  const windowSecs = parsePositiveInt(env.NS_RATE_WINDOW_SECS, DEFAULT_NS_RATE_WINDOW_SECS);
  const perIpLimit = parsePositiveInt(env.NS_RATE_PER_IP_LIMIT, DEFAULT_NS_RATE_PER_IP_LIMIT);
  const cfIp = request.headers.get("CF-Connecting-IP")?.trim() ?? "";
  if (cfIp.length > 0) {
    return checkScopedRateLimitD1(
      env,
      pepper,
      `aether-sync:v2:ns-ip:${cfIp}`,
      windowSecs,
      perIpLimit,
      nowMs,
    );
  }
  return checkScopedRateLimitD1(
    env,
    pepper,
    "aether-sync:v2:ns-ip-missing",
    windowSecs,
    perIpLimit * 4,
    nowMs,
  );
}

async function deletePairingRoomExplicit(env: Env, roomId: string): Promise<void> {
  await env.SYNC_DB.prepare("DELETE FROM pairing_messages WHERE room_id = ?")
    .bind(roomId)
    .run()
    .catch(() => undefined);
  await env.SYNC_DB.prepare("DELETE FROM pairing_rooms WHERE room_id = ?")
    .bind(roomId)
    .run()
    .catch(() => undefined);
}

/**
 * Read-only pre-authorization check executed BEFORE buffering bodies or performing D1 writes.
 */
async function preAuthorizeNamespace(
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
async function ensureNamespaceRow(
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

async function handlePairCreate(request: Request, env: Env, nowMs: number): Promise<Response> {
  const pepper = requireHmacPepper(env);
  const rateCheck = await checkPairCreateIpRateLimitD1(request, env, pepper, nowMs);
  if (!rateCheck.allowed) {
    return jsonResponse(
      429,
      { error: "pairing room creation rate limit exceeded" },
      { "Retry-After": String(rateCheck.retryAfterSecs) },
    );
  }

  const maxPairBytes = parsePositiveInt(env.MAX_PAIR_MSG_BYTES, DEFAULT_MAX_PAIR_MSG_BYTES);
  const rawBody = await readBoundedBody(request, maxPairBytes);
  if (rawBody === null) {
    return jsonResponse(413, { error: "pairing payload too large" });
  }

  let body: {
    ttlSecs?: number;
    senderRole?: string;
    role?: string;
    payloadB64?: string;
    message?: string;
  } = {};
  if (rawBody.byteLength > 0) {
    try {
      const parsed: unknown = JSON.parse(new TextDecoder().decode(toArrayBuffer(rawBody)));
      if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
        return jsonResponse(400, { error: "invalid JSON body" });
      }
      body = parsed as typeof body;
    } catch {
      return jsonResponse(400, { error: "invalid JSON body" });
    }
  }

  const defaultTtl = parsePositiveInt(env.PAIR_TTL_SECS, DEFAULT_PAIR_TTL_SECS);
  const ttlSecs = Math.min(
    Math.max(
      typeof body.ttlSecs === "number" && Number.isFinite(body.ttlSecs)
        ? Math.floor(body.ttlSecs)
        : defaultTtl,
      10,
    ),
    defaultTtl,
  );
  const maxAttempts = parsePositiveInt(env.PAIR_MAX_ATTEMPTS, DEFAULT_PAIR_MAX_ATTEMPTS);
  const roomId = generateRoomId();
  const roomToken = generateRoomToken();
  const expiresAtMs = nowMs + ttlSecs * 1000;
  const tokenHmac = await hmacSha256Hex(pepper, `aether-sync:v2:pair-token:${roomId}:${roomToken}`);

  // Explicit cleanup of expired pairing messages & rooms (safe even if foreign_keys PRAGMA is off).
  await env.SYNC_DB.prepare(
    "DELETE FROM pairing_messages WHERE room_id IN (SELECT room_id FROM pairing_rooms WHERE expires_at_ms <= ?)",
  )
    .bind(nowMs)
    .run()
    .catch(() => undefined);
  await env.SYNC_DB.prepare("DELETE FROM pairing_rooms WHERE expires_at_ms <= ?")
    .bind(nowMs)
    .run();

  const maxActiveRooms = parsePositiveInt(
    env.MAX_ACTIVE_PAIR_ROOMS,
    DEFAULT_MAX_ACTIVE_PAIR_ROOMS,
  );
  const rateWindowSecs = parsePositiveInt(
    env.PAIR_CREATE_RATE_WINDOW_SECS,
    DEFAULT_PAIR_CREATE_RATE_WINDOW_SECS,
  );

  // Atomically cap total active pairing rooms (per-IP D1 rate limiting prevents single-actor global lockout).
  const insertRes = await env.SYNC_DB.prepare(
    `INSERT INTO pairing_rooms (
       room_id, token_hmac, failed_attempts, max_attempts, created_at_ms, expires_at_ms, locked
     )
     SELECT ?, ?, 0, ?, ?, ?, 0
     WHERE (SELECT COUNT(*) FROM pairing_rooms WHERE expires_at_ms > ?) < ?`,
  )
    .bind(roomId, tokenHmac, maxAttempts, nowMs, expiresAtMs, nowMs, maxActiveRooms)
    .run();

  if (!insertRes.meta || (insertRes.meta.changes ?? 0) === 0) {
    return jsonResponse(
      429,
      { error: "pairing room capacity reached" },
      { "Retry-After": String(rateWindowSecs) },
    );
  }

  const initPayload = body.payloadB64 ?? body.message;
  if (typeof initPayload === "string" && initPayload.length > 0) {
    const rawRole =
      typeof body.senderRole === "string"
        ? body.senderRole
        : typeof body.role === "string"
          ? body.role
          : "initiator";
    const role = rawRole.slice(0, 32);
    await env.SYNC_DB.prepare(
      `INSERT INTO pairing_messages (room_id, seq, sender_role, payload_b64, created_at_ms)
       VALUES (?, 1, ?, ?, ?)`,
    )
      .bind(roomId, role, initPayload, nowMs)
      .run();
  }

  return jsonResponse(201, {
    roomId,
    roomToken,
    ttlSecs,
    expiresAtMs,
    maxAttempts,
  });
}

async function verifyRoomAndToken(
  request: Request,
  env: Env,
  roomId: string,
  nowMs: number,
): Promise<{ ok: true; room: PairingRoomRow } | { ok: false; response: Response }> {
  if (request.headers.has("X-Pairing-Code")) {
    return {
      ok: false,
      response: jsonResponse(400, {
        error: "legacy X-Pairing-Code header is rejected; authenticate with X-Pairing-Token",
      }),
    };
  }
  const suppliedToken = request.headers.get("X-Pairing-Token")?.trim() ?? "";
  if (suppliedToken.length === 0 || suppliedToken.length > 256) {
    return { ok: false, response: jsonResponse(401, { error: "missing X-Pairing-Token" }) };
  }

  const room = await env.SYNC_DB.prepare(
    "SELECT room_id, token_hmac, failed_attempts, max_attempts, created_at_ms, expires_at_ms, locked FROM pairing_rooms WHERE room_id = ?",
  )
    .bind(roomId)
    .first<PairingRoomRow>();

  if (!room) {
    return { ok: false, response: jsonResponse(404, { error: "pairing room not found" }) };
  }
  if (nowMs > room.expires_at_ms) {
    await deletePairingRoomExplicit(env, roomId);
    return { ok: false, response: jsonResponse(410, { error: "pairing room expired" }) };
  }
  if (room.locked !== 0 || room.failed_attempts >= room.max_attempts) {
    return {
      ok: false,
      response: jsonResponse(429, {
        error: "pairing room locked after max failed attempts",
        attemptsRemaining: 0,
      }),
    };
  }

  const pepper = requireHmacPepper(env);
  const candidateHmac = await hmacSha256Hex(
    pepper,
    `aether-sync:v2:pair-token:${roomId}:${suppliedToken}`,
  );
  if (!constantTimeEqualStrings(candidateHmac, room.token_hmac)) {
    const updated = await env.SYNC_DB.prepare(
      `UPDATE pairing_rooms
       SET failed_attempts = failed_attempts + 1,
           locked = CASE WHEN failed_attempts + 1 >= max_attempts THEN 1 ELSE 0 END
       WHERE room_id = ? AND locked = 0 AND failed_attempts < max_attempts
       RETURNING failed_attempts, max_attempts, locked`,
    )
      .bind(roomId)
      .first<{ failed_attempts: number; max_attempts: number; locked: number }>();

    if (!updated || updated.locked !== 0 || updated.failed_attempts >= updated.max_attempts) {
      await env.SYNC_DB.prepare("DELETE FROM pairing_messages WHERE room_id = ?")
        .bind(roomId)
        .run();
      return {
        ok: false,
        response: jsonResponse(429, {
          error: "pairing room locked after max failed attempts",
          attemptsRemaining: 0,
        }),
      };
    }
    return {
      ok: false,
      response: jsonResponse(403, {
        error: "invalid pairing token",
        attemptsRemaining: Math.max(0, updated.max_attempts - updated.failed_attempts),
      }),
    };
  }

  return { ok: true, room };
}

async function handlePairDelete(
  request: Request,
  env: Env,
  roomId: string,
  nowMs: number,
): Promise<Response> {
  const check = await verifyRoomAndToken(request, env, roomId, nowMs);
  if (!check.ok) return check.response;
  await deletePairingRoomExplicit(env, roomId);
  return jsonResponse(200, { deleted: true, roomId });
}

async function handlePairPostMsg(
  request: Request,
  env: Env,
  roomId: string,
  nowMs: number,
): Promise<Response> {
  const check = await verifyRoomAndToken(request, env, roomId, nowMs);
  if (!check.ok) return check.response;

  const maxPairBytes = parsePositiveInt(env.MAX_PAIR_MSG_BYTES, DEFAULT_MAX_PAIR_MSG_BYTES);
  const rawBody = await readBoundedBody(request, maxPairBytes);
  if (rawBody === null) {
    return jsonResponse(413, { error: "pairing message exceeds size cap" });
  }
  let body: {
    pairingCode?: unknown;
    senderRole?: string;
    role?: string;
    payloadB64?: string;
    message?: string;
  };
  try {
    const parsed: unknown = JSON.parse(new TextDecoder().decode(toArrayBuffer(rawBody)));
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return jsonResponse(400, { error: "invalid JSON body" });
    }
    body = parsed as typeof body;
  } catch {
    return jsonResponse(400, { error: "invalid JSON body" });
  }

  if (body.pairingCode !== undefined) {
    return jsonResponse(400, {
      error: "legacy pairingCode field is rejected; authenticate with X-Pairing-Token",
    });
  }

  const payload = body.payloadB64 ?? body.message;
  if (typeof payload !== "string" || payload.length === 0) {
    return jsonResponse(400, { error: "missing opaque pairing payloadB64/message" });
  }
  const rawRole =
    typeof body.senderRole === "string"
      ? body.senderRole
      : typeof body.role === "string"
        ? body.role
        : "peer";
  const role = rawRole.slice(0, 32);

  // Atomically gate on unlocked/unexpired room, enforce mailbox cap, and allocate next seq in one statement.
  const inserted = await env.SYNC_DB.prepare(
    `INSERT INTO pairing_messages (room_id, seq, sender_role, payload_b64, created_at_ms)
     SELECT
       r.room_id,
       COALESCE((SELECT MAX(seq) FROM pairing_messages WHERE room_id = r.room_id), 0) + 1,
       ?,
       ?,
       ?
     FROM pairing_rooms r
     WHERE r.room_id = ?
       AND r.locked = 0
       AND r.failed_attempts < r.max_attempts
       AND r.expires_at_ms >= ?
       AND (SELECT COUNT(*) FROM pairing_messages WHERE room_id = r.room_id) < ?
     RETURNING seq`,
  )
    .bind(role, payload, nowMs, roomId, nowMs, MAX_PAIR_ROOM_MESSAGES)
    .first<{ seq: number }>();

  if (!inserted) {
    const latestRoom = await env.SYNC_DB.prepare(
      "SELECT failed_attempts, max_attempts, expires_at_ms, locked FROM pairing_rooms WHERE room_id = ?",
    )
      .bind(roomId)
      .first<
        Pick<PairingRoomRow, "failed_attempts" | "max_attempts" | "expires_at_ms" | "locked">
      >();

    if (!latestRoom) {
      return jsonResponse(404, { error: "pairing room not found" });
    }
    if (nowMs > latestRoom.expires_at_ms) {
      await deletePairingRoomExplicit(env, roomId);
      return jsonResponse(410, { error: "pairing room expired" });
    }
    if (latestRoom.locked !== 0 || latestRoom.failed_attempts >= latestRoom.max_attempts) {
      return jsonResponse(429, {
        error: "pairing room locked after max failed attempts",
        attemptsRemaining: 0,
      });
    }
    return jsonResponse(429, { error: "pairing room mailbox full" });
  }

  return jsonResponse(201, {
    roomId,
    seq: inserted.seq,
    expiresAtMs: check.room.expires_at_ms,
  });
}

async function handlePairGetMsg(
  request: Request,
  url: URL,
  env: Env,
  roomId: string,
  nowMs: number,
): Promise<Response> {
  const check = await verifyRoomAndToken(request, env, roomId, nowMs);
  if (!check.ok) return check.response;

  const sinceSeq = Math.max(0, Number.parseInt(url.searchParams.get("since_seq") ?? "0", 10) || 0);
  // Atomically check room lock/expiry in the same snapshot as reading pairing messages.
  const { results } = await env.SYNC_DB.prepare(
    `SELECT
       r.expires_at_ms,
       r.locked,
       r.failed_attempts,
       r.max_attempts,
       m.seq,
       m.sender_role,
       m.payload_b64,
       m.created_at_ms
     FROM pairing_rooms r
     LEFT JOIN pairing_messages m
       ON m.room_id = r.room_id AND m.seq > ?
     WHERE r.room_id = ?
     ORDER BY m.seq ASC`,
  )
    .bind(sinceSeq, roomId)
    .all<{
      expires_at_ms: number;
      locked: number;
      failed_attempts: number;
      max_attempts: number;
      seq: number | null;
      sender_role: string | null;
      payload_b64: string | null;
      created_at_ms: number | null;
    }>();

  const roomRow = results[0];
  if (!roomRow) {
    return jsonResponse(404, { error: "pairing room not found" });
  }
  if (nowMs > roomRow.expires_at_ms) {
    await deletePairingRoomExplicit(env, roomId);
    return jsonResponse(410, { error: "pairing room expired" });
  }
  if (roomRow.locked !== 0 || roomRow.failed_attempts >= roomRow.max_attempts) {
    return jsonResponse(429, {
      error: "pairing room locked after max failed attempts",
      attemptsRemaining: 0,
    });
  }

  const messages: Array<{
    seq: number;
    senderRole: string;
    payloadB64: string;
    createdAtMs: number;
  }> = [];
  for (const r of results) {
    if (
      r.seq !== null &&
      r.sender_role !== null &&
      r.payload_b64 !== null &&
      r.created_at_ms !== null
    ) {
      messages.push({
        seq: r.seq,
        senderRole: r.sender_role,
        payloadB64: r.payload_b64,
        createdAtMs: r.created_at_ms,
      });
    }
  }

  return jsonResponse(200, {
    roomId,
    expiresAtMs: roomRow.expires_at_ms,
    messages,
  });
}

async function handlePushDelta(
  request: Request,
  env: Env,
  ns: string,
  nowMs: number,
): Promise<Response> {
  const token = extractBearerToken(request);
  if (!token) {
    return jsonResponse(401, { error: "missing Bearer authorization" });
  }
  // Read-only auth BEFORE buffering up to 4 MiB body (never creates namespace row on invalid input).
  const preAuth = await preAuthorizeNamespace(env, ns, token, true, nowMs);
  if (!preAuth.ok) return preAuth.response;

  const rate = await checkNsIpRateLimitD1(request, env, nowMs);
  if (!rate.allowed) {
    return jsonResponse(
      429,
      { error: "namespace API rate limit exceeded" },
      { "Retry-After": String(rate.retryAfterSecs) },
    );
  }

  const maxDelta = parsePositiveInt(env.MAX_DELTA_BYTES, DEFAULT_MAX_DELTA_BYTES);
  const contentType = (request.headers.get("Content-Type") ?? "").toLowerCase();
  const isJsonDelta = contentType.includes("application/json");
  const rawBodyCap = isJsonDelta ? Math.ceil((maxDelta * 4) / 3) + 4096 : maxDelta;
  const rawBody = await readBoundedBody(request, rawBodyCap);
  if (rawBody === null) {
    return jsonResponse(413, { error: "delta payload exceeds size cap" });
  }
  if (rawBody.byteLength === 0) {
    return jsonResponse(400, { error: "empty delta payload" });
  }

  let deltaBytes = rawBody;
  if (isJsonDelta) {
    try {
      const parsed: unknown = JSON.parse(new TextDecoder().decode(toArrayBuffer(rawBody)));
      if (
        !parsed ||
        typeof parsed !== "object" ||
        Array.isArray(parsed) ||
        typeof (parsed as { payloadB64?: unknown }).payloadB64 !== "string" ||
        (parsed as { payloadB64: string }).payloadB64.length === 0
      ) {
        return jsonResponse(400, { error: "JSON delta body must contain payloadB64" });
      }
      deltaBytes = decodeBase64((parsed as { payloadB64: string }).payloadB64);
      if (deltaBytes.byteLength > maxDelta) {
        return jsonResponse(413, { error: "decoded delta exceeds size cap" });
      }
    } catch {
      return jsonResponse(400, { error: "invalid JSON delta body" });
    }
  }

  const auth = await ensureNamespaceRow(
    env,
    ns,
    preAuth.presentedMac,
    preAuth.hasCapSecret,
    preAuth.row,
    nowMs,
  );
  if (!auth.ok) return auth.response;

  const maxNsDeltas = parsePositiveInt(env.MAX_NS_DELTAS, DEFAULT_MAX_NS_DELTAS);
  const maxNsBytes = parsePositiveInt(env.MAX_NS_BYTES, DEFAULT_MAX_NS_BYTES);

  // Atomically verify per-namespace delta count & byte quotas while reserving the monotonic seq.
  const reserved = await env.SYNC_DB.prepare(
    `UPDATE namespaces
     SET next_delta_seq = MAX(next_delta_seq, head_seq) + 1, updated_at_ms = ?
     WHERE namespace_id = ?
       AND (SELECT COUNT(*) FROM sync_deltas WHERE namespace_id = ? AND r2_key != ?) < ?
       AND (COALESCE((SELECT SUM(byte_len) FROM sync_deltas WHERE namespace_id = ? AND r2_key != ?), 0) + checkpoint_bytes + ?) <= ?
     RETURNING next_delta_seq`,
  )
    .bind(
      nowMs,
      ns,
      ns,
      MISSING_R2_KEY_SENTINEL,
      maxNsDeltas,
      ns,
      MISSING_R2_KEY_SENTINEL,
      deltaBytes.byteLength,
      maxNsBytes,
    )
    .first<{ next_delta_seq: number }>();

  if (!reserved) {
    const quotaRow = await env.SYNC_DB.prepare(
      `SELECT
         (SELECT COUNT(*) FROM sync_deltas WHERE namespace_id = ? AND r2_key != ?) AS cnt,
         COALESCE((SELECT SUM(byte_len) FROM sync_deltas WHERE namespace_id = ? AND r2_key != ?), 0) AS total_bytes,
         checkpoint_bytes
       FROM namespaces
       WHERE namespace_id = ?`,
    )
      .bind(ns, MISSING_R2_KEY_SENTINEL, ns, MISSING_R2_KEY_SENTINEL, ns)
      .first<{ cnt: number; total_bytes: number; checkpoint_bytes: number }>();
    if (quotaRow && quotaRow.cnt >= maxNsDeltas) {
      return jsonResponse(429, { error: "namespace delta count quota exceeded" });
    }
    if (quotaRow && quotaRow.total_bytes + quotaRow.checkpoint_bytes + deltaBytes.byteLength > maxNsBytes) {
      return jsonResponse(429, { error: "namespace storage byte quota exceeded" });
    }
    return jsonResponse(500, { error: "failed to allocate delta sequence" });
  }
  const seq = reserved.next_delta_seq;
  const r2Key = `namespaces/${ns}/deltas/${seq.toString().padStart(12, "0")}.aetherdelta`;
  const digestHex = await sha256Hex(deltaBytes);

  try {
    await env.SYNC_BUCKET.put(r2Key, toArrayBuffer(deltaBytes), {
      customMetadata: {
        namespaceId: ns,
        seq: String(seq),
        sha256: digestHex,
      },
    });
  } catch (err) {
    // Record an explicit gap tombstone row so subsequent pulls advance past this failed seq.
    // Propagate sentinel-insert errors instead of silently advancing head_seq past an unrecorded gap.
    console.error("[sync-relay] R2 put failed; recording gap tombstone", { ns, seq, err });
    const sentinelRes = await env.SYNC_DB.prepare(
      `INSERT OR IGNORE INTO sync_deltas (namespace_id, seq, r2_key, sha256_hex, byte_len, created_at_ms)
       VALUES (?, ?, ?, '', 0, ?)`,
    )
      .bind(ns, seq, MISSING_R2_KEY_SENTINEL, nowMs)
      .run();
    if (!sentinelRes.success) {
      throw new Error(`failed to insert gap tombstone for ${ns} seq ${seq}`);
    }
    const headRes = await env.SYNC_DB.prepare(
      "UPDATE namespaces SET head_seq = MAX(head_seq, ?), updated_at_ms = ? WHERE namespace_id = ?",
    )
      .bind(seq, nowMs, ns)
      .run();
    if (!headRes.success) {
      throw new Error(`failed to advance head_seq after gap tombstone for ${ns} seq ${seq}`);
    }
    return jsonResponse(502, { error: "failed to store delta payload" });
  }

  try {
    await env.SYNC_DB.prepare(
      `INSERT INTO sync_deltas (namespace_id, seq, r2_key, sha256_hex, byte_len, created_at_ms)
       VALUES (?, ?, ?, ?, ?, ?)`,
    )
      .bind(ns, seq, r2Key, digestHex, deltaBytes.byteLength, nowMs)
      .run();
    await env.SYNC_DB.prepare(
      `UPDATE namespaces
       SET head_seq = MAX(head_seq, ?), updated_at_ms = ?
       WHERE namespace_id = ?`,
    )
      .bind(seq, nowMs, ns)
      .run();
  } catch (err) {
    await env.SYNC_DB.prepare("DELETE FROM sync_deltas WHERE namespace_id = ? AND seq = ?")
      .bind(ns, seq)
      .run()
      .catch(() => undefined);
    await env.SYNC_BUCKET.delete(r2Key).catch(async (delErr) => {
      console.error("[sync-relay] failed to roll back R2 delta blob; queueing retry", { r2Key, delErr });
      await enqueuePendingR2Deletes(env, [r2Key], nowMs);
    });
    throw err;
  }

  await sweepPendingR2Deletes(env, nowMs, 8);

  return jsonResponse(201, {
    namespaceId: ns,
    seq,
    bytes: deltaBytes.byteLength,
    sha256: digestHex,
    createdAtMs: nowMs,
  });
}

async function handlePullDeltas(
  request: Request,
  url: URL,
  env: Env,
  ns: string,
  nowMs: number,
): Promise<Response> {
  const token = extractBearerToken(request);
  if (!token) {
    return jsonResponse(401, { error: "missing Bearer authorization" });
  }
  const auth = await preAuthorizeNamespace(env, ns, token, false, nowMs);
  if (!auth.ok || !auth.row) {
    return auth.ok ? jsonResponse(404, { error: "namespace not found" }) : auth.response;
  }

  const rate = await checkNsIpRateLimitD1(request, env, nowMs);
  if (!rate.allowed) {
    return jsonResponse(
      429,
      { error: "namespace API rate limit exceeded" },
      { "Retry-After": String(rate.retryAfterSecs) },
    );
  }

  const sinceRaw = url.searchParams.get("since_seq") ?? url.searchParams.get("since") ?? "0";
  const sinceSeq = Math.max(0, Number.parseInt(sinceRaw, 10) || 0);
  const limitRaw = url.searchParams.get("limit");
  const limit = Math.min(
    MAX_DELTAS_PER_PULL,
    Math.max(1, Number.parseInt(limitRaw ?? String(DEFAULT_DELTAS_PER_PULL), 10) || DEFAULT_DELTAS_PER_PULL),
  );
  const maxPullRawBytes = parsePositiveInt(env.MAX_PULL_RAW_BYTES, DEFAULT_MAX_PULL_RAW_BYTES);

  const { results } = await env.SYNC_DB.prepare(
    `SELECT seq, r2_key, sha256_hex, byte_len, created_at_ms
     FROM sync_deltas
     WHERE namespace_id = ? AND seq > ?
     ORDER BY seq ASC
     LIMIT ?`,
  )
    .bind(ns, sinceSeq, limit + 1)
    .all<DeltaRow>();

  const deltas: Array<{
    seq: number;
    bytes: number;
    sha256: string;
    createdAtMs: number;
    payloadB64: string;
  }> = [];
  const missingSeqs: number[] = [];
  let cumulativeBytes = 0;
  let hasMore = false;
  let nextSinceSeq = sinceSeq;
  let expectedSeq = Math.max(sinceSeq + 1, auth.row.compacted_before_seq + 1);

  for (const row of results) {
    if (deltas.length >= limit) {
      hasMore = true;
      break;
    }
    if (row.r2_key === MISSING_R2_KEY_SENTINEL) {
      missingSeqs.push(row.seq);
      nextSinceSeq = Math.max(nextSinceSeq, row.seq);
      expectedSeq = Math.max(expectedSeq, row.seq + 1);
      continue;
    }
    if (deltas.length > 0 && cumulativeBytes + row.byte_len > maxPullRawBytes) {
      hasMore = true;
      break;
    }
    const obj = await env.SYNC_BUCKET.get(row.r2_key);
    if (!obj) {
      console.error("[sync-relay] missing R2 delta object during pull", { ns, seq: row.seq, r2Key: row.r2_key });
      missingSeqs.push(row.seq);
      nextSinceSeq = Math.max(nextSinceSeq, row.seq);
      expectedSeq = Math.max(expectedSeq, row.seq + 1);
      continue;
    }
    const bytes = new Uint8Array(await obj.arrayBuffer());
    if (deltas.length > 0 && cumulativeBytes + bytes.byteLength > maxPullRawBytes) {
      hasMore = true;
      break;
    }
    // Only report implicit numeric gaps as permanently absent once the subsequent row is past grace window
    // so an in-flight concurrent push is never skipped prematurely.
    if (row.seq > expectedSeq && nowMs - row.created_at_ms > STALE_SEQ_GAP_GRACE_MS) {
      for (let g = expectedSeq; g < row.seq; g++) {
        missingSeqs.push(g);
      }
    }
    cumulativeBytes += bytes.byteLength;
    nextSinceSeq = Math.max(nextSinceSeq, row.seq);
    expectedSeq = Math.max(expectedSeq, row.seq + 1);
    deltas.push({
      seq: row.seq,
      bytes: row.byte_len,
      sha256: row.sha256_hex,
      createdAtMs: row.created_at_ms,
      payloadB64: encodeBase64(bytes),
    });
  }

  return jsonResponse(200, {
    namespaceId: ns,
    sinceSeq,
    nextSinceSeq,
    hasMore,
    missingSeqs,
    headSeq: auth.row.head_seq,
    compactedBeforeSeq: auth.row.compacted_before_seq,
    deltas,
  });
}

async function handleGetCheckpoint(
  request: Request,
  env: Env,
  ns: string,
  nowMs: number,
): Promise<Response> {
  const token = extractBearerToken(request);
  if (!token) {
    return jsonResponse(401, { error: "missing Bearer authorization" });
  }
  const auth = await preAuthorizeNamespace(env, ns, token, false, nowMs);
  if (!auth.ok || !auth.row) {
    return auth.ok ? jsonResponse(404, { error: "namespace not found" }) : auth.response;
  }

  const rate = await checkNsIpRateLimitD1(request, env, nowMs);
  if (!rate.allowed) {
    return jsonResponse(
      429,
      { error: "namespace API rate limit exceeded" },
      { "Retry-After": String(rate.retryAfterSecs) },
    );
  }

  if (!auth.row.checkpoint_etag) {
    return jsonResponse(404, { error: "checkpoint not found" });
  }

  const ckptKey = auth.row.checkpoint_r2_key ?? `namespaces/${ns}/checkpoint.bin`;
  const obj = await env.SYNC_BUCKET.get(ckptKey);
  if (!obj) {
    return jsonResponse(404, { error: "checkpoint not found" });
  }

  return new Response(obj.body, {
    status: 200,
    headers: {
      "Content-Type": "application/octet-stream",
      ETag: auth.row.checkpoint_etag,
      "X-Checkpoint-Seq": String(auth.row.compacted_before_seq),
      "Cache-Control": "no-store",
      "X-Content-Type-Options": "nosniff",
    },
  });
}

async function handlePutCheckpoint(
  request: Request,
  url: URL,
  env: Env,
  ns: string,
  nowMs: number,
): Promise<Response> {
  const token = extractBearerToken(request);
  if (!token) {
    return jsonResponse(401, { error: "missing Bearer authorization" });
  }
  // Read-only auth + If-Match + body/header validation BEFORE inserting namespace row in D1.
  const preAuth = await preAuthorizeNamespace(env, ns, token, true, nowMs);
  if (!preAuth.ok) return preAuth.response;

  const rate = await checkNsIpRateLimitD1(request, env, nowMs);
  if (!rate.allowed) {
    return jsonResponse(
      429,
      { error: "namespace API rate limit exceeded" },
      { "Retry-After": String(rate.retryAfterSecs) },
    );
  }

  const ifMatch = request.headers.get("If-Match")?.trim() ?? null;
  const currentEtag = preAuth.row?.checkpoint_etag ?? null;
  if (currentEtag !== null) {
    if (!ifMatch || !constantTimeEqualStrings(ifMatch, currentEtag)) {
      return jsonResponse(
        412,
        { error: "checkpoint ETag mismatch", currentEtag },
        { ETag: currentEtag },
      );
    }
  } else if (ifMatch !== null && ifMatch !== "*") {
    return jsonResponse(412, { error: "checkpoint does not exist yet" });
  }

  const rawThroughHeader = request.headers.get("X-Compacted-Through-Seq");
  const rawThroughParam = rawThroughHeader ?? url.searchParams.get("through_seq");
  let requestedThroughSeq: number | null = null;
  if (rawThroughParam !== null) {
    const trimmed = rawThroughParam.trim();
    if (!/^\d+$/.test(trimmed)) {
      return jsonResponse(400, { error: "invalid X-Compacted-Through-Seq value" });
    }
    const parsed = Number(trimmed);
    if (!Number.isSafeInteger(parsed) || parsed < 0) {
      return jsonResponse(400, { error: "invalid X-Compacted-Through-Seq value" });
    }
    requestedThroughSeq = parsed;
  }

  const maxCkpt = parsePositiveInt(env.MAX_CHECKPOINT_BYTES, DEFAULT_MAX_CHECKPOINT_BYTES);
  const body = await readBoundedBody(request, maxCkpt);
  if (body === null) {
    return jsonResponse(413, { error: "checkpoint payload exceeds size cap" });
  }
  if (body.byteLength === 0) {
    return jsonResponse(400, { error: "empty checkpoint payload" });
  }

  const auth = await ensureNamespaceRow(
    env,
    ns,
    preAuth.presentedMac,
    preAuth.hasCapSecret,
    preAuth.row,
    nowMs,
  );
  if (!auth.ok) return auth.response;

  // Derive upper compaction bound from MAX(seq) actually committed in sync_deltas (never namespaces.head_seq).
  const maxDeltaRow = await env.SYNC_DB.prepare(
    "SELECT MAX(seq) AS max_seq FROM sync_deltas WHERE namespace_id = ?",
  )
    .bind(ns)
    .first<{ max_seq: number | null }>();
  const committedMaxSeq = Math.max(auth.row.compacted_before_seq, maxDeltaRow?.max_seq ?? 0);

  // Default to compacted_before_seq (never head_seq) when header is omitted so unmerged deltas survive.
  const throughSeq = Math.min(
    committedMaxSeq,
    Math.max(auth.row.compacted_before_seq, requestedThroughSeq ?? auth.row.compacted_before_seq),
  );

  const maxNsBytes = parsePositiveInt(env.MAX_NS_BYTES, DEFAULT_MAX_NS_BYTES);
  const remainingRow = await env.SYNC_DB.prepare(
    "SELECT COALESCE(SUM(byte_len), 0) AS total_bytes FROM sync_deltas WHERE namespace_id = ? AND seq > ? AND r2_key != ?",
  )
    .bind(ns, throughSeq, MISSING_R2_KEY_SENTINEL)
    .first<{ total_bytes: number }>();
  if ((remainingRow?.total_bytes ?? 0) + body.byteLength > maxNsBytes) {
    return jsonResponse(429, { error: "namespace storage byte quota exceeded" });
  }

  const bodyHash = await sha256Hex(body);
  const versionUuid = crypto.randomUUID();
  const nextEtag = `"ckpt-${throughSeq}-${nowMs}-${bodyHash.slice(0, 16)}-${versionUuid.slice(0, 8)}"`;
  const ckptKey = `checkpoints/${ns}/${nowMs}-${versionUuid}.bin`;
  const previousKey =
    auth.row.checkpoint_r2_key ?? (currentEtag !== null ? `namespaces/${ns}/checkpoint.bin` : null);

  await env.SYNC_BUCKET.put(ckptKey, toArrayBuffer(body), {
    customMetadata: {
      namespaceId: ns,
      etag: nextEtag,
      compactedThroughSeq: String(throughSeq),
      sha256: bodyHash,
    },
  });

  // Optimistic CAS in D1 ensuring concurrent checkpoint writers cannot overwrite silently
  let casUpdate: D1Result;
  try {
    casUpdate =
      currentEtag !== null
        ? await env.SYNC_DB.prepare(
            `UPDATE namespaces
             SET checkpoint_etag = ?, checkpoint_r2_key = ?, checkpoint_bytes = ?, checkpoint_updated_at_ms = ?,
                 compacted_before_seq = MAX(compacted_before_seq, ?), updated_at_ms = ?
             WHERE namespace_id = ? AND checkpoint_etag = ?`,
          )
            .bind(nextEtag, ckptKey, body.byteLength, nowMs, throughSeq, nowMs, ns, currentEtag)
            .run()
        : await env.SYNC_DB.prepare(
            `UPDATE namespaces
             SET checkpoint_etag = ?, checkpoint_r2_key = ?, checkpoint_bytes = ?, checkpoint_updated_at_ms = ?,
                 compacted_before_seq = MAX(compacted_before_seq, ?), updated_at_ms = ?
             WHERE namespace_id = ? AND checkpoint_etag IS NULL`,
          )
            .bind(nextEtag, ckptKey, body.byteLength, nowMs, throughSeq, nowMs, ns)
            .run();
  } catch (err) {
    try {
      const latest = await env.SYNC_DB.prepare(
        "SELECT checkpoint_r2_key FROM namespaces WHERE namespace_id = ?",
      )
        .bind(ns)
        .first<{ checkpoint_r2_key: string | null }>();
      if (latest?.checkpoint_r2_key !== ckptKey) {
        await env.SYNC_BUCKET.delete(ckptKey).catch(async (delErr) => {
          console.error("[sync-relay] failed to delete losing checkpoint blob; queueing retry", { ckptKey, delErr });
          await enqueuePendingR2Deletes(env, [ckptKey], nowMs);
        });
      }
    } catch {
      // D1 unreachable: intentionally leave orphan for GC.
    }
    throw err;
  }

  if (!casUpdate.meta || (casUpdate.meta.changes ?? 0) === 0) {
    try {
      const latest = await env.SYNC_DB.prepare(
        "SELECT checkpoint_r2_key FROM namespaces WHERE namespace_id = ?",
      )
        .bind(ns)
        .first<{ checkpoint_r2_key: string | null }>();
      if (latest?.checkpoint_r2_key !== ckptKey) {
        await env.SYNC_BUCKET.delete(ckptKey).catch(async (delErr) => {
          console.error("[sync-relay] failed to delete CAS-conflict checkpoint blob; queueing retry", { ckptKey, delErr });
          await enqueuePendingR2Deletes(env, [ckptKey], nowMs);
        });
      }
    } catch {
      // D1 unreachable: intentionally leave orphan for GC.
    }
    return jsonResponse(412, { error: "concurrent checkpoint CAS conflict" });
  }

  if (previousKey && previousKey !== ckptKey) {
    await env.SYNC_BUCKET.delete(previousKey).catch(async (delErr) => {
      console.error("[sync-relay] failed to delete previous checkpoint blob; queueing retry", { previousKey, delErr });
      await enqueuePendingR2Deletes(env, [previousKey], nowMs);
    });
  }

  // Prune compacted deltas from R2 and D1
  const { results: toPrune } = await env.SYNC_DB.prepare(
    "SELECT seq, r2_key FROM sync_deltas WHERE namespace_id = ? AND seq <= ?",
  )
    .bind(ns, throughSeq)
    .all<{ seq: number; r2_key: string }>();

  if (toPrune.length > 0) {
    const failedKeys = await deleteR2KeysInBatches(
      env.SYNC_BUCKET,
      toPrune.map((d) => d.r2_key),
    );
    if (failedKeys.length > 0) {
      console.error("[sync-relay] failed R2 deletes during checkpoint compaction; queueing retry", { ns, failedKeys });
      await enqueuePendingR2Deletes(env, failedKeys, nowMs);
    }
    await env.SYNC_DB.prepare("DELETE FROM sync_deltas WHERE namespace_id = ? AND seq <= ?")
      .bind(ns, throughSeq)
      .run();
    if (failedKeys.length === 0) {
      await sweepPendingR2Deletes(env, nowMs);
    }
  } else {
    await sweepPendingR2Deletes(env, nowMs);
  }

  return jsonResponse(
    200,
    {
      namespaceId: ns,
      etag: nextEtag,
      compactedThroughSeq: throughSeq,
      prunedDeltas: toPrune.length,
      bytes: body.byteLength,
    },
    { ETag: nextEtag },
  );
}

async function handlePostSendTab(
  request: Request,
  env: Env,
  ns: string,
  nowMs: number,
): Promise<Response> {
  const token = extractBearerToken(request);
  if (!token) {
    return jsonResponse(401, { error: "missing Bearer authorization" });
  }
  // Read-only auth BEFORE buffering/parsing body or inserting namespace row in D1.
  const preAuth = await preAuthorizeNamespace(env, ns, token, true, nowMs);
  if (!preAuth.ok) return preAuth.response;

  const rate = await checkNsIpRateLimitD1(request, env, nowMs);
  if (!rate.allowed) {
    return jsonResponse(
      429,
      { error: "namespace API rate limit exceeded" },
      { "Retry-After": String(rate.retryAfterSecs) },
    );
  }

  const maxBytes = parsePositiveInt(env.MAX_SEND_TAB_BYTES, DEFAULT_MAX_SEND_TAB_BYTES);
  const rawBody = await readBoundedBody(request, maxBytes);
  if (rawBody === null) {
    return jsonResponse(413, { error: "send-tab payload exceeds size cap" });
  }

  let parsed: {
    id?: string;
    targetDeviceId?: string;
    encryptedPayloadB64?: string;
    nonceB64?: string;
  };
  try {
    const rawParsed: unknown = JSON.parse(new TextDecoder().decode(toArrayBuffer(rawBody)));
    if (!rawParsed || typeof rawParsed !== "object" || Array.isArray(rawParsed)) {
      return jsonResponse(400, { error: "invalid JSON send-tab payload" });
    }
    parsed = rawParsed as typeof parsed;
  } catch {
    return jsonResponse(400, { error: "invalid JSON send-tab payload" });
  }

  const auth = await ensureNamespaceRow(
    env,
    ns,
    preAuth.presentedMac,
    preAuth.hasCapSecret,
    preAuth.row,
    nowMs,
  );
  if (!auth.ok) return auth.response;

  const itemId =
    typeof parsed.id === "string" && parsed.id.trim().length > 0
      ? parsed.id.trim().slice(0, 128)
      : generateRoomId();
  const targetDeviceId =
    typeof parsed.targetDeviceId === "string" && parsed.targetDeviceId.trim().length > 0
      ? parsed.targetDeviceId.trim().slice(0, 128)
      : null;

  const updated = await env.SYNC_DB.prepare(
    `UPDATE namespaces
     SET send_tab_head_seq = send_tab_head_seq + 1, updated_at_ms = ?
     WHERE namespace_id = ?
     RETURNING send_tab_head_seq`,
  )
    .bind(nowMs, ns)
    .first<{ send_tab_head_seq: number }>();

  if (!updated) {
    return jsonResponse(500, { error: "failed to allocate send-tab sequence" });
  }
  const seq = updated.send_tab_head_seq;
  const payloadJson = new TextDecoder().decode(toArrayBuffer(rawBody));
  await env.SYNC_DB.prepare(
    `INSERT INTO send_tab_inbox (namespace_id, seq, item_id, target_device_id, payload_json, created_at_ms)
     VALUES (?, ?, ?, ?, ?, ?)`,
  )
    .bind(ns, seq, itemId, targetDeviceId, payloadJson, nowMs)
    .run();

  const broadcastCutoffMs = nowMs - BROADCAST_SEND_TAB_TTL_MS;
  await env.SYNC_DB.prepare(
    "DELETE FROM send_tab_inbox WHERE namespace_id = ? AND target_device_id IS NULL AND created_at_ms < ?",
  )
    .bind(ns, broadcastCutoffMs)
    .run();

  const maxInbox = parsePositiveInt(env.MAX_SEND_TAB_INBOX, DEFAULT_MAX_SEND_TAB_INBOX);
  await env.SYNC_DB.prepare(
    `DELETE FROM send_tab_inbox
     WHERE namespace_id = ?
       AND seq NOT IN (
         SELECT seq FROM send_tab_inbox WHERE namespace_id = ? ORDER BY seq DESC LIMIT ?
       )`,
  )
    .bind(ns, ns, maxInbox)
    .run();

  return jsonResponse(201, {
    namespaceId: ns,
    id: itemId,
    seq,
    createdAtMs: nowMs,
  });
}

async function querySendTabRows(
  env: Env,
  ns: string,
  sinceSeq: number,
  targetDevice: string | null,
  consume: boolean,
  nowMs: number,
): Promise<SendTabRow[]> {
  const broadcastCutoffMs = nowMs - BROADCAST_SEND_TAB_TTL_MS;
  await env.SYNC_DB.prepare(
    "DELETE FROM send_tab_inbox WHERE namespace_id = ? AND target_device_id IS NULL AND created_at_ms < ?",
  )
    .bind(ns, broadcastCutoffMs)
    .run();

  if (!consume) {
    const { results } = targetDevice
      ? await env.SYNC_DB.prepare(
          `SELECT seq, item_id, target_device_id, payload_json, created_at_ms
           FROM send_tab_inbox
           WHERE namespace_id = ? AND seq > ? AND (
             (target_device_id IS NULL AND created_at_ms >= ?)
             OR target_device_id = ?
           )
           ORDER BY seq ASC`,
        )
          .bind(ns, sinceSeq, broadcastCutoffMs, targetDevice)
          .all<SendTabRow>()
      : await env.SYNC_DB.prepare(
          `SELECT seq, item_id, target_device_id, payload_json, created_at_ms
           FROM send_tab_inbox
           WHERE namespace_id = ? AND seq > ? AND (
             target_device_id IS NOT NULL
             OR created_at_ms >= ?
           )
           ORDER BY seq ASC`,
        )
          .bind(ns, sinceSeq, broadcastCutoffMs)
          .all<SendTabRow>();
    return results;
  }

  // Never delete fresh broadcast rows (target_device_id IS NULL) on per-device consume=true;
  // rely on since_seq + maxInbox cap + 7-day TTL so every paired device receives broadcasts.
  const { results: broadcasts } = await env.SYNC_DB.prepare(
    `SELECT seq, item_id, target_device_id, payload_json, created_at_ms
     FROM send_tab_inbox
     WHERE namespace_id = ? AND seq > ? AND target_device_id IS NULL AND created_at_ms >= ?
     ORDER BY seq ASC`,
  )
    .bind(ns, sinceSeq, broadcastCutoffMs)
    .all<SendTabRow>();

  // Atomic consume via SQLite/D1 DELETE ... RETURNING for targeted rows only.
  let consumedTargeted: SendTabRow[];
  try {
    const { results } = targetDevice
      ? await env.SYNC_DB.prepare(
          `DELETE FROM send_tab_inbox
           WHERE namespace_id = ? AND seq > ? AND target_device_id = ?
           RETURNING seq, item_id, target_device_id, payload_json, created_at_ms`,
        )
          .bind(ns, sinceSeq, targetDevice)
          .all<SendTabRow>()
      : await env.SYNC_DB.prepare(
          `DELETE FROM send_tab_inbox
           WHERE namespace_id = ? AND seq > ? AND target_device_id IS NOT NULL
           RETURNING seq, item_id, target_device_id, payload_json, created_at_ms`,
        )
          .bind(ns, sinceSeq)
          .all<SendTabRow>();
    consumedTargeted = results;
  } catch (err) {
    const msg = err instanceof Error ? err.message.toLowerCase() : String(err).toLowerCase();
    if (!msg.includes("returning") && !msg.includes("syntax")) {
      throw err;
    }
    // Fallback for SQLite engines lacking DELETE ... RETURNING: claim each targeted row atomically.
    const { results: candidates } = targetDevice
      ? await env.SYNC_DB.prepare(
          `SELECT seq, item_id, target_device_id, payload_json, created_at_ms
           FROM send_tab_inbox
           WHERE namespace_id = ? AND seq > ? AND target_device_id = ?
           ORDER BY seq ASC`,
        )
          .bind(ns, sinceSeq, targetDevice)
          .all<SendTabRow>()
      : await env.SYNC_DB.prepare(
          `SELECT seq, item_id, target_device_id, payload_json, created_at_ms
           FROM send_tab_inbox
           WHERE namespace_id = ? AND seq > ? AND target_device_id IS NOT NULL
           ORDER BY seq ASC`,
        )
          .bind(ns, sinceSeq)
          .all<SendTabRow>();

    consumedTargeted = [];
    for (const row of candidates) {
      const del = await env.SYNC_DB.prepare(
        "DELETE FROM send_tab_inbox WHERE namespace_id = ? AND seq = ? AND target_device_id IS NOT NULL",
      )
        .bind(ns, row.seq)
        .run();
      if ((del.meta?.changes ?? 0) > 0) {
        consumedTargeted.push(row);
      }
    }
  }
  return [...broadcasts, ...consumedTargeted].sort((a, b) => a.seq - b.seq);
}

async function handleGetSendTab(
  request: Request,
  url: URL,
  env: Env,
  ns: string,
  nowMs: number,
): Promise<Response> {
  const token = extractBearerToken(request);
  if (!token) {
    return jsonResponse(401, { error: "missing Bearer authorization" });
  }
  const auth = await preAuthorizeNamespace(env, ns, token, false, nowMs);
  if (!auth.ok || !auth.row) {
    return auth.ok ? jsonResponse(404, { error: "namespace not found" }) : auth.response;
  }
  const rate = await checkNsIpRateLimitD1(request, env, nowMs);
  if (!rate.allowed) {
    return jsonResponse(
      429,
      { error: "namespace API rate limit exceeded" },
      { "Retry-After": String(rate.retryAfterSecs) },
    );
  }

  const sinceSeq = Math.max(0, Number.parseInt(url.searchParams.get("since_seq") ?? "0", 10) || 0);
  const targetDevice = url.searchParams.get("target_device_id")?.trim() ?? null;
  const consume = url.searchParams.get("consume") === "true";

  const results = await querySendTabRows(env, ns, sinceSeq, targetDevice, consume, nowMs);

  const items: Array<{
    seq: number;
    id: string;
    targetDeviceId: string | null;
    payload: unknown;
    createdAtMs: number;
  }> = [];
  for (const r of results) {
    let payload: unknown;
    try {
      payload = JSON.parse(r.payload_json);
    } catch {
      continue;
    }
    items.push({
      seq: r.seq,
      id: r.item_id,
      targetDeviceId: r.target_device_id,
      payload,
      createdAtMs: r.created_at_ms,
    });
  }

  return jsonResponse(200, {
    namespaceId: ns,
    headSeq: auth.row.send_tab_head_seq,
    items,
  });
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    const path = url.pathname;
    const method = request.method.toUpperCase();
    const nowMs = Date.now();

    if (path === "/health") {
      if (method === "GET") {
        return jsonResponse(200, {
          status: "ok",
          service: "aether-sync-relay",
          version: 2,
          timestampMs: nowMs,
        });
      }
      return jsonResponse(405, { error: "method not allowed" }, { Allow: "GET" });
    }

    try {
      if (path === "/v2/pair/create") {
        if (method === "POST") {
          return await handlePairCreate(request, env, nowMs);
        }
        return jsonResponse(405, { error: "method not allowed" }, { Allow: "POST" });
      }

      const pairMsgMatch = path.match(/^\/v2\/pair\/([^/]+)\/msg$/);
      if (pairMsgMatch && pairMsgMatch[1] !== undefined) {
        const roomId = pairMsgMatch[1];
        if (!SAFE_SEGMENT_RE.test(roomId)) {
          return jsonResponse(400, { error: "invalid room_id" });
        }
        if (method === "POST") {
          return await handlePairPostMsg(request, env, roomId, nowMs);
        }
        if (method === "GET") {
          return await handlePairGetMsg(request, url, env, roomId, nowMs);
        }
        return jsonResponse(405, { error: "method not allowed" }, { Allow: "GET, POST" });
      }

      const pairRoomMatch = path.match(/^\/v2\/pair\/([^/]+)$/);
      if (pairRoomMatch && pairRoomMatch[1] !== undefined) {
        const roomId = pairRoomMatch[1];
        if (!SAFE_SEGMENT_RE.test(roomId)) {
          return jsonResponse(400, { error: "invalid room_id" });
        }
        if (method === "DELETE") {
          return await handlePairDelete(request, env, roomId, nowMs);
        }
        return jsonResponse(405, { error: "method not allowed" }, { Allow: "DELETE" });
      }

      const nsMatch = path.match(/^\/v2\/ns\/([^/]+)\/(deltas|checkpoint|send-tab)$/);
      if (nsMatch && nsMatch[1] !== undefined && nsMatch[2] !== undefined) {
        const ns = nsMatch[1];
        const resource = nsMatch[2];
        if (!SAFE_SEGMENT_RE.test(ns)) {
          return jsonResponse(400, { error: "invalid namespace_id" });
        }

        if (resource === "deltas") {
          if (method === "POST") return await handlePushDelta(request, env, ns, nowMs);
          if (method === "GET") return await handlePullDeltas(request, url, env, ns, nowMs);
          return jsonResponse(405, { error: "method not allowed" }, { Allow: "GET, POST" });
        } else if (resource === "checkpoint") {
          if (method === "GET") return await handleGetCheckpoint(request, env, ns, nowMs);
          if (method === "PUT") return await handlePutCheckpoint(request, url, env, ns, nowMs);
          return jsonResponse(405, { error: "method not allowed" }, { Allow: "GET, PUT" });
        } else if (resource === "send-tab") {
          if (method === "POST") return await handlePostSendTab(request, env, ns, nowMs);
          if (method === "GET") return await handleGetSendTab(request, url, env, ns, nowMs);
          return jsonResponse(405, { error: "method not allowed" }, { Allow: "GET, POST" });
        }
      }
    } catch (err) {
      if (err instanceof ServerMisconfiguredError) {
        return jsonResponse(500, { error: err.message });
      }
      throw err;
    }

    return jsonResponse(404, { error: "not found" });
  },
};
