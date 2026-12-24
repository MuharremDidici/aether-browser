/**
 * Aether Sync v2 — Zero-Knowledge Cloudflare Workers + R2 + D1 Relay
 *
 * Implements the full Sync v2 API on Cloudflare Workers Free/Paid tier ($0–$5/mo):
 * - GET  /health
 * - POST /v2/pair/create                   (6-char Crockford Base32, 180s TTL, max 3 attempts)
 * - POST /v2/pair/:room_id/msg             (opaque E2EE pairing code-room mailbox)
 * - GET  /v2/pair/:room_id/msg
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
  MAX_SEND_TAB_BYTES?: string;
  MAX_SEND_TAB_INBOX?: string;
  MAX_OPEN_NAMESPACES?: string;
  OPEN_NAMESPACE_IDLE_TTL_SECS?: string;
}

const CROCKFORD_ALPHABET = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const SAFE_SEGMENT_RE = /^[A-Za-z0-9_-]{4,128}$/;
const DEFAULT_PAIR_TTL_SECS = 180;
const DEFAULT_PAIR_MAX_ATTEMPTS = 3;
const DEFAULT_MAX_PAIR_MSG_BYTES = 16 * 1024;
const DEFAULT_MAX_ACTIVE_PAIR_ROOMS = 1000;
const DEFAULT_PAIR_CREATE_RATE_WINDOW_SECS = 60;
const DEFAULT_PAIR_CREATE_RATE_LIMIT = 120;
const DEFAULT_PAIR_CREATE_PER_IP_LIMIT = 20;
const MAX_PAIR_ROOM_MESSAGES = 16;
const MAX_PAIR_RATE_MAP_ENTRIES = 4096;
const DEFAULT_MAX_DELTA_BYTES = 4 * 1024 * 1024;
const DEFAULT_MAX_CHECKPOINT_BYTES = 32 * 1024 * 1024;
const DEFAULT_MAX_SEND_TAB_BYTES = 64 * 1024;
const DEFAULT_MAX_SEND_TAB_INBOX = 100;
const DEFAULT_MAX_OPEN_NAMESPACES = 1000;
const DEFAULT_OPEN_NAMESPACE_IDLE_TTL_SECS = 30 * 24 * 60 * 60;
const NAMESPACE_TOUCH_INTERVAL_MS = 60 * 60 * 1000;
const OPEN_NAMESPACE_EVICT_BATCH = 16;
const R2_DELETE_BATCH_SIZE = 500;
const MAX_DELTAS_PER_PULL = 500;
const DEFAULT_DELTAS_PER_PULL = 100;

interface RateWindowEntry {
  windowStartMs: number;
  count: number;
}

const pairCreateRateBuckets = new Map<string, RateWindowEntry>();

interface PairingRoomRow {
  room_id: string;
  code_hmac: string;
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

function generatePairingCode(): string {
  const rnd = new Uint8Array(6);
  crypto.getRandomValues(rnd);
  let out = "";
  for (let i = 0; i < 6; i++) {
    const ch = CROCKFORD_ALPHABET[(rnd[i] ?? 0) & 0x1f];
    if (ch !== undefined) {
      out += ch;
    }
  }
  return out;
}

function normalizePairingCode(raw: string): string | null {
  const cleaned = raw.replace(/[\s-]/g, "").toUpperCase();
  if (cleaned.length !== 6) return null;
  for (let i = 0; i < 6; i++) {
    const ch = cleaned[i];
    if (ch === undefined || !CROCKFORD_ALPHABET.includes(ch)) {
      return null;
    }
  }
  return cleaned;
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

async function deleteR2KeysInBatches(bucket: R2Bucket, keys: string[]): Promise<void> {
  for (let i = 0; i < keys.length; i += R2_DELETE_BATCH_SIZE) {
    const batch = keys.slice(i, i + R2_DELETE_BATCH_SIZE);
    if (batch.length > 0) {
      await bucket.delete(batch);
    }
  }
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
      await deleteR2KeysInBatches(env.SYNC_BUCKET, r2Keys).catch(() => undefined);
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
  return evicted;
}

function checkPairCreateIpRateLimit(
  request: Request,
  env: Env,
  nowMs: number,
): { allowed: true } | { allowed: false; retryAfterSecs: number } {
  const windowSecs = parsePositiveInt(
    env.PAIR_CREATE_RATE_WINDOW_SECS,
    DEFAULT_PAIR_CREATE_RATE_WINDOW_SECS,
  );
  const windowMs = windowSecs * 1000;
  const perIpLimit = parsePositiveInt(
    env.PAIR_CREATE_PER_IP_LIMIT,
    DEFAULT_PAIR_CREATE_PER_IP_LIMIT,
  );
  // Trust only Cloudflare edge-injected CF-Connecting-IP (never client-spoofable X-Forwarded-For).
  const clientKey = request.headers.get("CF-Connecting-IP")?.trim() || "anonymous";

  const existing = pairCreateRateBuckets.get(clientKey);
  if (!existing || nowMs - existing.windowStartMs >= windowMs || nowMs < existing.windowStartMs) {
    if (!existing && pairCreateRateBuckets.size >= MAX_PAIR_RATE_MAP_ENTRIES) {
      for (const [key, entry] of pairCreateRateBuckets) {
        if (nowMs - entry.windowStartMs >= windowMs || nowMs < entry.windowStartMs) {
          pairCreateRateBuckets.delete(key);
        }
      }
      if (pairCreateRateBuckets.size >= MAX_PAIR_RATE_MAP_ENTRIES) {
        const oldestKey = pairCreateRateBuckets.keys().next().value;
        if (oldestKey !== undefined) {
          pairCreateRateBuckets.delete(oldestKey);
        }
      }
    }
    pairCreateRateBuckets.set(clientKey, { windowStartMs: nowMs, count: 1 });
    return { allowed: true };
  }

  if (existing.count >= perIpLimit) {
    const remainingMs = Math.max(1000, windowMs - (nowMs - existing.windowStartMs));
    return { allowed: false, retryAfterSecs: Math.ceil(remainingMs / 1000) };
  }

  existing.count += 1;
  return { allowed: true };
}

async function authorizeNamespace(
  env: Env,
  ns: string,
  token: string,
  allowCreate: boolean,
  nowMs: number,
): Promise<{ ok: true; row: NamespaceRow } | { ok: false; response: Response }> {
  const pepper = requireHmacPepper(env);
  const capSecret = env.SYNC_CAPABILITY_SECRET?.trim() ?? "";
  const hasCapSecret = capSecret.length > 0;
  if (hasCapSecret) {
    const expectedCap = await hmacSha256Hex(
      capSecret,
      `aether-sync:v2:cap:${ns}`,
    );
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
    // Periodically refresh updated_at_ms for read-active namespaces so they are not evicted as idle.
    if (nowMs - existing.updated_at_ms >= NAMESPACE_TOUCH_INTERVAL_MS) {
      await env.SYNC_DB.prepare(
        "UPDATE namespaces SET updated_at_ms = ? WHERE namespace_id = ? AND updated_at_ms < ?",
      )
        .bind(nowMs, ns, nowMs)
        .run()
        .catch(() => undefined);
    }
    return { ok: true, row: existing };
  }

  if (!allowCreate) {
    return {
      ok: false,
      response: jsonResponse(404, { error: "namespace not found" }),
    };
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
    // Guard open self-hosted mode against unbounded namespace creation when SYNC_CAPABILITY_SECRET is unset,
    // while allowing abandoned namespaces past OPEN_NAMESPACE_IDLE_TTL_SECS to be reclaimed.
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
  const rateCheck = checkPairCreateIpRateLimit(request, env, nowMs);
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
  const pairingCode = generatePairingCode();
  const expiresAtMs = nowMs + ttlSecs * 1000;
  const codeHmac = await hmacSha256Hex(pepper, `aether-sync:v2:pair:${roomId}:${pairingCode}`);

  // Opportunistic cleanup of expired rooms (free-tier friendly without cron overhead)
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
  const globalRateLimit = parsePositiveInt(
    env.PAIR_CREATE_RATE_LIMIT,
    DEFAULT_PAIR_CREATE_RATE_LIMIT,
  );
  const rateWindowStartMs = nowMs - rateWindowSecs * 1000;

  // Atomically cap total active pairing rooms and global creation rate in D1.
  const insertRes = await env.SYNC_DB.prepare(
    `INSERT INTO pairing_rooms (
       room_id, code_hmac, failed_attempts, max_attempts, created_at_ms, expires_at_ms, locked
     )
     SELECT ?, ?, 0, ?, ?, ?, 0
     WHERE (SELECT COUNT(*) FROM pairing_rooms WHERE expires_at_ms > ?) < ?
       AND (SELECT COUNT(*) FROM pairing_rooms WHERE created_at_ms >= ?) < ?`,
  )
    .bind(
      roomId,
      codeHmac,
      maxAttempts,
      nowMs,
      expiresAtMs,
      nowMs,
      maxActiveRooms,
      rateWindowStartMs,
      globalRateLimit,
    )
    .run();

  if (!insertRes.meta || (insertRes.meta.changes ?? 0) === 0) {
    return jsonResponse(
      429,
      { error: "pairing room capacity or rate limit reached" },
      { "Retry-After": String(rateWindowSecs) },
    );
  }

  const initPayload = body.payloadB64 ?? body.message;
  if (typeof initPayload === "string" && initPayload.length > 0) {
    const role = (body.senderRole ?? body.role ?? "initiator").slice(0, 32);
    await env.SYNC_DB.prepare(
      `INSERT INTO pairing_messages (room_id, seq, sender_role, payload_b64, created_at_ms)
       VALUES (?, 1, ?, ?, ?)`,
    )
      .bind(roomId, role, initPayload, nowMs)
      .run();
  }

  return jsonResponse(201, {
    roomId,
    pairingCode,
    ttlSecs,
    expiresAtMs,
    maxAttempts,
  });
}

async function verifyRoomAndCode(
  env: Env,
  roomId: string,
  suppliedCode: string | null,
  nowMs: number,
): Promise<{ ok: true; room: PairingRoomRow } | { ok: false; response: Response }> {
  if (suppliedCode === null || suppliedCode.trim().length === 0) {
    return { ok: false, response: jsonResponse(401, { error: "missing pairing code" }) };
  }

  const room = await env.SYNC_DB.prepare(
    "SELECT room_id, code_hmac, failed_attempts, max_attempts, created_at_ms, expires_at_ms, locked FROM pairing_rooms WHERE room_id = ?",
  )
    .bind(roomId)
    .first<PairingRoomRow>();

  if (!room) {
    return { ok: false, response: jsonResponse(404, { error: "pairing room not found" }) };
  }
  if (nowMs > room.expires_at_ms) {
    await env.SYNC_DB.prepare("DELETE FROM pairing_rooms WHERE room_id = ?").bind(roomId).run();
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

  const normalized = normalizePairingCode(suppliedCode);
  const pepper = requireHmacPepper(env);
  const candidateHmac = normalized
    ? await hmacSha256Hex(pepper, `aether-sync:v2:pair:${roomId}:${normalized}`)
    : "";
  if (!normalized || !constantTimeEqualStrings(candidateHmac, room.code_hmac)) {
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
        error: "invalid pairing code",
        attemptsRemaining: Math.max(0, updated.max_attempts - updated.failed_attempts),
      }),
    };
  }

  return { ok: true, room };
}

async function handlePairPostMsg(
  request: Request,
  env: Env,
  roomId: string,
  nowMs: number,
): Promise<Response> {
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

  const headerCode = request.headers.get("X-Pairing-Code");
  const bodyCode = typeof body.pairingCode === "string" ? body.pairingCode : null;
  const suppliedCode =
    headerCode !== null && headerCode.trim().length > 0
      ? headerCode
      : bodyCode !== null && bodyCode.trim().length > 0
        ? bodyCode
        : null;
  const check = await verifyRoomAndCode(env, roomId, suppliedCode, nowMs);
  if (!check.ok) return check.response;

  const payload = body.payloadB64 ?? body.message;
  if (typeof payload !== "string" || payload.length === 0) {
    return jsonResponse(400, { error: "missing opaque pairing payloadB64/message" });
  }
  const role = (body.senderRole ?? body.role ?? "peer").slice(0, 32);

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
      await env.SYNC_DB.prepare("DELETE FROM pairing_rooms WHERE room_id = ?").bind(roomId).run();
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
  const suppliedCode = request.headers.get("X-Pairing-Code");
  const check = await verifyRoomAndCode(env, roomId, suppliedCode, nowMs);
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
    await env.SYNC_DB.prepare("DELETE FROM pairing_rooms WHERE room_id = ?").bind(roomId).run();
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
  // Authenticate Bearer credential BEFORE buffering up to 4 MiB request body.
  const auth = await authorizeNamespace(env, ns, token, true, nowMs);
  if (!auth.ok) return auth.response;

  const maxDelta = parsePositiveInt(env.MAX_DELTA_BYTES, DEFAULT_MAX_DELTA_BYTES);
  const rawBody = await readBoundedBody(request, maxDelta);
  if (rawBody === null) {
    return jsonResponse(413, { error: "delta payload exceeds size cap" });
  }
  if (rawBody.byteLength === 0) {
    return jsonResponse(400, { error: "empty delta payload" });
  }

  let deltaBytes = rawBody;
  const contentType = (request.headers.get("Content-Type") ?? "").toLowerCase();
  if (contentType.includes("application/json")) {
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

  const updated = await env.SYNC_DB.prepare(
    `UPDATE namespaces
     SET head_seq = head_seq + 1, updated_at_ms = ?
     WHERE namespace_id = ?
     RETURNING head_seq`,
  )
    .bind(nowMs, ns)
    .first<{ head_seq: number }>();

  if (!updated) {
    return jsonResponse(500, { error: "failed to allocate delta sequence" });
  }
  const seq = updated.head_seq;
  const r2Key = `namespaces/${ns}/deltas/${seq.toString().padStart(12, "0")}.aetherdelta`;
  const digestHex = await sha256Hex(deltaBytes);

  await env.SYNC_BUCKET.put(r2Key, toArrayBuffer(deltaBytes), {
    customMetadata: {
      namespaceId: ns,
      seq: String(seq),
      sha256: digestHex,
    },
  });

  try {
    await env.SYNC_DB.prepare(
      `INSERT INTO sync_deltas (namespace_id, seq, r2_key, sha256_hex, byte_len, created_at_ms)
       VALUES (?, ?, ?, ?, ?, ?)`,
    )
      .bind(ns, seq, r2Key, digestHex, deltaBytes.byteLength, nowMs)
      .run();
  } catch (err) {
    await env.SYNC_BUCKET.delete(r2Key).catch(() => undefined);
    throw err;
  }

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
  const auth = await authorizeNamespace(env, ns, token, false, nowMs);
  if (!auth.ok) return auth.response;

  const sinceRaw = url.searchParams.get("since_seq") ?? url.searchParams.get("since") ?? "0";
  const sinceSeq = Math.max(0, Number.parseInt(sinceRaw, 10) || 0);
  const limitRaw = url.searchParams.get("limit");
  const limit = Math.min(
    MAX_DELTAS_PER_PULL,
    Math.max(1, Number.parseInt(limitRaw ?? String(DEFAULT_DELTAS_PER_PULL), 10) || DEFAULT_DELTAS_PER_PULL),
  );

  const { results } = await env.SYNC_DB.prepare(
    `SELECT seq, r2_key, sha256_hex, byte_len, created_at_ms
     FROM sync_deltas
     WHERE namespace_id = ? AND seq > ?
     ORDER BY seq ASC
     LIMIT ?`,
  )
    .bind(ns, sinceSeq, limit)
    .all<DeltaRow>();

  const deltas: Array<{
    seq: number;
    bytes: number;
    sha256: string;
    createdAtMs: number;
    payloadB64: string;
  }> = [];

  for (const row of results) {
    const obj = await env.SYNC_BUCKET.get(row.r2_key);
    if (!obj) continue;
    const bytes = new Uint8Array(await obj.arrayBuffer());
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
  const auth = await authorizeNamespace(env, ns, token, false, nowMs);
  if (!auth.ok) return auth.response;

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
  // Authenticate Bearer credential and verify If-Match BEFORE buffering up to 32 MiB request body.
  const auth = await authorizeNamespace(env, ns, token, true, nowMs);
  if (!auth.ok) return auth.response;

  const ifMatch = request.headers.get("If-Match")?.trim() ?? null;
  const currentEtag = auth.row.checkpoint_etag;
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

  const maxCkpt = parsePositiveInt(env.MAX_CHECKPOINT_BYTES, DEFAULT_MAX_CHECKPOINT_BYTES);
  const body = await readBoundedBody(request, maxCkpt);
  if (body === null) {
    return jsonResponse(413, { error: "checkpoint payload exceeds size cap" });
  }
  if (body.byteLength === 0) {
    return jsonResponse(400, { error: "empty checkpoint payload" });
  }

  const throughRaw =
    request.headers.get("X-Compacted-Through-Seq") ??
    url.searchParams.get("through_seq") ??
    String(auth.row.head_seq);
  const throughSeq = Math.min(
    auth.row.head_seq,
    Math.max(auth.row.compacted_before_seq, Number.parseInt(throughRaw, 10) || 0),
  );

  const bodyHash = await sha256Hex(body);
  const versionUuid = crypto.randomUUID();
  const nextEtag = `"ckpt-${throughSeq}-${nowMs}-${bodyHash.slice(0, 16)}-${versionUuid.slice(0, 8)}"`;
  // Unique per-version key guarantees previousKey can never be re-activated by a concurrent writer
  // with identical checkpoint content (eliminating the ABA same-hash delete race).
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
    // Only delete ckptKey if D1 explicitly confirms another key is active; if D1 is unreachable,
    // leave ckptKey as an orphan for GC rather than risking deletion of a committed checkpoint.
    try {
      const latest = await env.SYNC_DB.prepare(
        "SELECT checkpoint_r2_key FROM namespaces WHERE namespace_id = ?",
      )
        .bind(ns)
        .first<{ checkpoint_r2_key: string | null }>();
      if (latest?.checkpoint_r2_key !== ckptKey) {
        await env.SYNC_BUCKET.delete(ckptKey).catch(() => undefined);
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
        await env.SYNC_BUCKET.delete(ckptKey).catch(() => undefined);
      }
    } catch {
      // D1 unreachable: intentionally leave orphan for GC.
    }
    return jsonResponse(412, { error: "concurrent checkpoint CAS conflict" });
  }

  if (previousKey && previousKey !== ckptKey) {
    await env.SYNC_BUCKET.delete(previousKey).catch(() => undefined);
  }

  // Prune compacted deltas from R2 and D1
  const { results: toPrune } = await env.SYNC_DB.prepare(
    "SELECT seq, r2_key FROM sync_deltas WHERE namespace_id = ? AND seq <= ?",
  )
    .bind(ns, throughSeq)
    .all<{ seq: number; r2_key: string }>();

  if (toPrune.length > 0) {
    await deleteR2KeysInBatches(
      env.SYNC_BUCKET,
      toPrune.map((d) => d.r2_key),
    );
    await env.SYNC_DB.prepare("DELETE FROM sync_deltas WHERE namespace_id = ? AND seq <= ?")
      .bind(ns, throughSeq)
      .run();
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
  // Authenticate Bearer credential BEFORE buffering/parsing request body.
  const auth = await authorizeNamespace(env, ns, token, true, nowMs);
  if (!auth.ok) return auth.response;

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

  const seq = updated?.send_tab_head_seq ?? 1;
  const payloadJson = new TextDecoder().decode(toArrayBuffer(rawBody));
  await env.SYNC_DB.prepare(
    `INSERT INTO send_tab_inbox (namespace_id, seq, item_id, target_device_id, payload_json, created_at_ms)
     VALUES (?, ?, ?, ?, ?, ?)`,
  )
    .bind(ns, seq, itemId, targetDeviceId, payloadJson, nowMs)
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
): Promise<SendTabRow[]> {
  if (!consume) {
    const { results } = targetDevice
      ? await env.SYNC_DB.prepare(
          `SELECT seq, item_id, target_device_id, payload_json, created_at_ms
           FROM send_tab_inbox
           WHERE namespace_id = ? AND seq > ? AND (target_device_id IS NULL OR target_device_id = ?)
           ORDER BY seq ASC`,
        )
          .bind(ns, sinceSeq, targetDevice)
          .all<SendTabRow>()
      : await env.SYNC_DB.prepare(
          `SELECT seq, item_id, target_device_id, payload_json, created_at_ms
           FROM send_tab_inbox
           WHERE namespace_id = ? AND seq > ?
           ORDER BY seq ASC`,
        )
          .bind(ns, sinceSeq)
          .all<SendTabRow>();
    return results;
  }

  // Atomic consume via SQLite/D1 DELETE ... RETURNING prevents duplicate delivery under concurrency.
  try {
    const { results } = targetDevice
      ? await env.SYNC_DB.prepare(
          `DELETE FROM send_tab_inbox
           WHERE namespace_id = ? AND seq > ? AND (target_device_id IS NULL OR target_device_id = ?)
           RETURNING seq, item_id, target_device_id, payload_json, created_at_ms`,
        )
          .bind(ns, sinceSeq, targetDevice)
          .all<SendTabRow>()
      : await env.SYNC_DB.prepare(
          `DELETE FROM send_tab_inbox
           WHERE namespace_id = ? AND seq > ?
           RETURNING seq, item_id, target_device_id, payload_json, created_at_ms`,
        )
          .bind(ns, sinceSeq)
          .all<SendTabRow>();
    return [...results].sort((a, b) => a.seq - b.seq);
  } catch (err) {
    const msg = err instanceof Error ? err.message.toLowerCase() : String(err).toLowerCase();
    if (!msg.includes("returning") && !msg.includes("syntax")) {
      throw err;
    }
    // Fallback for SQLite engines lacking DELETE ... RETURNING: claim each row atomically
    // via single-row DELETE and return only rows actually deleted by this consumer.
    const { results: candidates } = targetDevice
      ? await env.SYNC_DB.prepare(
          `SELECT seq, item_id, target_device_id, payload_json, created_at_ms
           FROM send_tab_inbox
           WHERE namespace_id = ? AND seq > ? AND (target_device_id IS NULL OR target_device_id = ?)
           ORDER BY seq ASC`,
        )
          .bind(ns, sinceSeq, targetDevice)
          .all<SendTabRow>()
      : await env.SYNC_DB.prepare(
          `SELECT seq, item_id, target_device_id, payload_json, created_at_ms
           FROM send_tab_inbox
           WHERE namespace_id = ? AND seq > ?
           ORDER BY seq ASC`,
        )
          .bind(ns, sinceSeq)
          .all<SendTabRow>();

    const claimed: SendTabRow[] = [];
    for (const row of candidates) {
      const del = await env.SYNC_DB.prepare(
        "DELETE FROM send_tab_inbox WHERE namespace_id = ? AND seq = ?",
      )
        .bind(ns, row.seq)
        .run();
      if ((del.meta?.changes ?? 0) > 0) {
        claimed.push(row);
      }
    }
    return claimed;
  }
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
  const auth = await authorizeNamespace(env, ns, token, false, nowMs);
  if (!auth.ok) return auth.response;

  const sinceSeq = Math.max(0, Number.parseInt(url.searchParams.get("since_seq") ?? "0", 10) || 0);
  const targetDevice = url.searchParams.get("target_device_id")?.trim() ?? null;
  const consume = url.searchParams.get("consume") === "true";

  const results = await querySendTabRows(env, ns, sinceSeq, targetDevice, consume);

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

    if (method === "GET" && path === "/health") {
      return jsonResponse(200, {
        status: "ok",
        service: "aether-sync-relay",
        version: 2,
        timestampMs: nowMs,
      });
    }

    try {
      if (method === "POST" && path === "/v2/pair/create") {
        return await handlePairCreate(request, env, nowMs);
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
        } else if (resource === "checkpoint") {
          if (method === "GET") return await handleGetCheckpoint(request, env, ns, nowMs);
          if (method === "PUT") return await handlePutCheckpoint(request, url, env, ns, nowMs);
        } else if (resource === "send-tab") {
          if (method === "POST") return await handlePostSendTab(request, env, ns, nowMs);
          if (method === "GET") return await handleGetSendTab(request, url, env, ns, nowMs);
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
