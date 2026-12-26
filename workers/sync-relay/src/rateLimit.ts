/**
 * Isolated D1 rate limiters for `/v2/pair/*` (`pair_rate_limits`) and `/v2/ns/*` (`ns_rate_limits`).
 *
 * Each table has its own independent row cap and prunes strictly against its own configured
 * window (no shared 60-minute floor), so IPv6 churn on unauthenticated pairing cannot cause
 * a global 429 lockout on authenticated sync namespaces.
 */

import {
  DEFAULT_NS_RATE_PER_IP_LIMIT,
  DEFAULT_NS_RATE_WINDOW_SECS,
  DEFAULT_PAIR_CREATE_PER_IP_LIMIT,
  DEFAULT_PAIR_CREATE_RATE_LIMIT,
  DEFAULT_PAIR_CREATE_RATE_WINDOW_SECS,
  DEFAULT_PAIR_OPS_PER_IP_LIMIT,
  type Env,
  hmacSha256Hex,
  MAX_NS_RATE_LIMIT_ROWS,
  MAX_PAIR_RATE_LIMIT_ROWS,
  parsePositiveInt,
  requireHmacPepper,
} from "./auth.ts";

interface RateLimitSqlSet {
  pruneSql: string;
  updateSql: string;
  existsSql: string;
  insertSql: string;
  maxRows: number;
}

const PAIR_RATE_SQL: RateLimitSqlSet = {
  pruneSql: "DELETE FROM pair_rate_limits WHERE window_start_ms <= ?",
  updateSql: `UPDATE pair_rate_limits
     SET count = CASE WHEN window_start_ms <= ? THEN 1 ELSE count + 1 END,
         window_start_ms = CASE WHEN window_start_ms <= ? THEN ? ELSE window_start_ms END
     WHERE ip_hash = ? AND (window_start_ms <= ? OR count < ?)`,
  existsSql: "SELECT 1 AS hit FROM pair_rate_limits WHERE ip_hash = ?",
  insertSql: `INSERT OR IGNORE INTO pair_rate_limits (ip_hash, window_start_ms, count)
     SELECT ?, ?, 1
     WHERE (SELECT COUNT(*) FROM pair_rate_limits) < ?`,
  maxRows: MAX_PAIR_RATE_LIMIT_ROWS,
};

const NS_RATE_SQL: RateLimitSqlSet = {
  pruneSql: "DELETE FROM ns_rate_limits WHERE window_start_ms <= ?",
  updateSql: `UPDATE ns_rate_limits
     SET count = CASE WHEN window_start_ms <= ? THEN 1 ELSE count + 1 END,
         window_start_ms = CASE WHEN window_start_ms <= ? THEN ? ELSE window_start_ms END
     WHERE ip_hash = ? AND (window_start_ms <= ? OR count < ?)`,
  existsSql: "SELECT 1 AS hit FROM ns_rate_limits WHERE ip_hash = ?",
  insertSql: `INSERT OR IGNORE INTO ns_rate_limits (ip_hash, window_start_ms, count)
     SELECT ?, ?, 1
     WHERE (SELECT COUNT(*) FROM ns_rate_limits) < ?`,
  maxRows: MAX_NS_RATE_LIMIT_ROWS,
};

async function checkScopedRateLimitD1(
  env: Env,
  sql: RateLimitSqlSet,
  pepper: string,
  bucketId: string,
  windowSecs: number,
  limit: number,
  nowMs: number,
): Promise<{ allowed: true } | { allowed: false; retryAfterSecs: number }> {
  const windowMs = windowSecs * 1000;
  const cutoffMs = nowMs - windowMs;
  const keyHash = await hmacSha256Hex(pepper, bucketId);

  // Prune rows strictly older than this table's own window so expired buckets clear immediately.
  await env.SYNC_DB.prepare(sql.pruneSql).bind(cutoffMs).run().catch(() => undefined);

  const updated = await env.SYNC_DB.prepare(sql.updateSql)
    .bind(cutoffMs, cutoffMs, nowMs, keyHash, cutoffMs, limit)
    .run();

  if (updated.meta && (updated.meta.changes ?? 0) > 0) {
    return { allowed: true };
  }

  const existing = await env.SYNC_DB.prepare(sql.existsSql)
    .bind(keyHash)
    .first<{ hit: number }>();
  if (existing) {
    return { allowed: false, retryAfterSecs: windowSecs };
  }

  const inserted = await env.SYNC_DB.prepare(sql.insertSql)
    .bind(keyHash, nowMs, sql.maxRows)
    .run();

  if (!inserted.meta || (inserted.meta.changes ?? 0) === 0) {
    return { allowed: false, retryAfterSecs: windowSecs };
  }
  return { allowed: true };
}

export async function checkPairCreateIpRateLimitD1(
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

  const globalCheck = await checkScopedRateLimitD1(
    env,
    PAIR_RATE_SQL,
    pepper,
    "aether-sync:v2:pair-global",
    windowSecs,
    globalLimit,
    nowMs,
  );
  if (!globalCheck.allowed) {
    return globalCheck;
  }

  // Trust only Cloudflare edge-injected CF-Connecting-IP (never client-spoofable X-Forwarded-For).
  const cfIp = request.headers.get("CF-Connecting-IP")?.trim() ?? "";
  if (cfIp.length > 0) {
    return checkScopedRateLimitD1(
      env,
      PAIR_RATE_SQL,
      pepper,
      `aether-sync:v2:pair-ip:${cfIp}`,
      windowSecs,
      perIpLimit,
      nowMs,
    );
  }
  return checkScopedRateLimitD1(
    env,
    PAIR_RATE_SQL,
    pepper,
    "aether-sync:v2:pair-ip-missing",
    windowSecs,
    Math.max(perIpLimit, globalLimit),
    nowMs,
  );
}

export async function checkPairOpsIpRateLimitD1(
  request: Request,
  env: Env,
  pepper: string,
  nowMs: number,
): Promise<{ allowed: true } | { allowed: false; retryAfterSecs: number }> {
  const windowSecs = parsePositiveInt(
    env.PAIR_CREATE_RATE_WINDOW_SECS,
    DEFAULT_PAIR_CREATE_RATE_WINDOW_SECS,
  );
  const perIpLimit = parsePositiveInt(
    env.PAIR_OPS_PER_IP_LIMIT,
    DEFAULT_PAIR_OPS_PER_IP_LIMIT,
  );
  // Trust only Cloudflare edge-injected CF-Connecting-IP (never client-spoofable X-Forwarded-For).
  const cfIp = request.headers.get("CF-Connecting-IP")?.trim() ?? "";
  if (cfIp.length > 0) {
    return checkScopedRateLimitD1(
      env,
      PAIR_RATE_SQL,
      pepper,
      `aether-sync:v2:pair-ops-ip:${cfIp}`,
      windowSecs,
      perIpLimit,
      nowMs,
    );
  }
  return checkScopedRateLimitD1(
    env,
    PAIR_RATE_SQL,
    pepper,
    "aether-sync:v2:pair-ops-ip-missing",
    windowSecs,
    perIpLimit * 4,
    nowMs,
  );
}

export async function checkNsIpRateLimitD1(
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
      NS_RATE_SQL,
      pepper,
      `aether-sync:v2:ns-ip:${cfIp}`,
      windowSecs,
      perIpLimit,
      nowMs,
    );
  }
  return checkScopedRateLimitD1(
    env,
    NS_RATE_SQL,
    pepper,
    "aether-sync:v2:ns-ip-missing",
    windowSecs,
    perIpLimit * 4,
    nowMs,
  );
}
