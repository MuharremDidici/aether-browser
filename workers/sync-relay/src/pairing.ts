/**
 * Zero-knowledge X25519 pairing mailbox handlers authenticated solely by opaque `roomToken`.
 */

import {
  constantTimeEqualStrings,
  DEFAULT_MAX_ACTIVE_PAIR_ROOMS,
  DEFAULT_MAX_PAIR_MSG_BYTES,
  DEFAULT_PAIR_CREATE_RATE_WINDOW_SECS,
  DEFAULT_PAIR_MAX_ATTEMPTS,
  DEFAULT_PAIR_TTL_SECS,
  type Env,
  generateRoomId,
  generateRoomToken,
  hmacSha256Hex,
  jsonResponse,
  MAX_PAIR_ROOM_MESSAGES,
  type PairingRoomRow,
  parsePositiveInt,
  readBoundedBody,
  requireHmacPepper,
  toArrayBuffer,
} from "./auth.ts";
import { checkPairCreateIpRateLimitD1, checkPairOpsIpRateLimitD1 } from "./rateLimit.ts";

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

export async function handlePairCreate(
  request: Request,
  env: Env,
  nowMs: number,
): Promise<Response> {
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

export async function handlePairDelete(
  request: Request,
  env: Env,
  roomId: string,
  nowMs: number,
): Promise<Response> {
  const pepper = requireHmacPepper(env);
  const rateCheck = await checkPairOpsIpRateLimitD1(request, env, pepper, nowMs);
  if (!rateCheck.allowed) {
    return jsonResponse(
      429,
      { error: "pairing API rate limit exceeded" },
      { "Retry-After": String(rateCheck.retryAfterSecs) },
    );
  }
  const check = await verifyRoomAndToken(request, env, roomId, nowMs);
  if (!check.ok) return check.response;
  await deletePairingRoomExplicit(env, roomId);
  return jsonResponse(200, { deleted: true, roomId });
}

export async function handlePairPostMsg(
  request: Request,
  env: Env,
  roomId: string,
  nowMs: number,
): Promise<Response> {
  const pepper = requireHmacPepper(env);
  const rateCheck = await checkPairOpsIpRateLimitD1(request, env, pepper, nowMs);
  if (!rateCheck.allowed) {
    return jsonResponse(
      429,
      { error: "pairing API rate limit exceeded" },
      { "Retry-After": String(rateCheck.retryAfterSecs) },
    );
  }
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

export async function handlePairGetMsg(
  request: Request,
  url: URL,
  env: Env,
  roomId: string,
  nowMs: number,
): Promise<Response> {
  const pepper = requireHmacPepper(env);
  const rateCheck = await checkPairOpsIpRateLimitD1(request, env, pepper, nowMs);
  if (!rateCheck.allowed) {
    return jsonResponse(
      429,
      { error: "pairing API rate limit exceeded" },
      { "Retry-After": String(rateCheck.retryAfterSecs) },
    );
  }
  const check = await verifyRoomAndToken(request, env, roomId, nowMs);
  if (!check.ok) return check.response;

  const sinceSeq = Math.max(0, Number.parseInt(url.searchParams.get("since_seq") ?? "0", 10) || 0);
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
