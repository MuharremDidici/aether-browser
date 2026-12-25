/**
 * Send-Tab continuity inbox handlers for `/v2/ns/:ns/send-tab`.
 */

import {
  BROADCAST_SEND_TAB_TTL_MS,
  DEFAULT_MAX_SEND_TAB_BYTES,
  DEFAULT_MAX_SEND_TAB_INBOX,
  ensureNamespaceRow,
  type Env,
  extractBearerToken,
  generateRoomId,
  jsonResponse,
  parsePositiveInt,
  preAuthorizeNamespace,
  readBoundedBody,
  type SendTabRow,
  toArrayBuffer,
} from "./auth.ts";
import { checkNsIpRateLimitD1 } from "./rateLimit.ts";

export async function handlePostSendTab(
  request: Request,
  env: Env,
  ns: string,
  nowMs: number,
): Promise<Response> {
  const token = extractBearerToken(request);
  if (!token) {
    return jsonResponse(401, { error: "missing Bearer authorization" });
  }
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

  const { results: broadcasts } = await env.SYNC_DB.prepare(
    `SELECT seq, item_id, target_device_id, payload_json, created_at_ms
     FROM send_tab_inbox
     WHERE namespace_id = ? AND seq > ? AND target_device_id IS NULL AND created_at_ms >= ?
     ORDER BY seq ASC`,
  )
    .bind(ns, sinceSeq, broadcastCutoffMs)
    .all<SendTabRow>();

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

export async function handleGetSendTab(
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
