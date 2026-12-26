/**
 * Encrypted delta log and ETag CAS checkpoint handlers for `/v2/ns/:ns/*`.
 */

import {
  CHECKPOINT_DELETE_GRACE_MS,
  constantTimeEqualStrings,
  decodeBase64,
  DEFAULT_DELTAS_PER_PULL,
  DEFAULT_MAX_CHECKPOINT_BYTES,
  DEFAULT_MAX_DELTA_BYTES,
  DEFAULT_MAX_NS_BYTES,
  DEFAULT_MAX_NS_DELTAS,
  DEFAULT_MAX_PULL_RAW_BYTES,
  type DeltaRow,
  encodeBase64,
  enqueuePendingR2Deletes,
  ensureNamespaceRow,
  type Env,
  extractBearerToken,
  jsonResponse,
  MAX_DELTAS_PER_PULL,
  MISSING_R2_KEY_SENTINEL,
  parsePositiveInt,
  preAuthorizeNamespace,
  readBoundedBody,
  sha256Hex,
  STALE_SEQ_GAP_GRACE_MS,
  sweepPendingR2Deletes,
  toArrayBuffer,
} from "./auth.ts";
import { checkNsIpRateLimitD1 } from "./rateLimit.ts";

export async function handlePushDelta(
  request: Request,
  env: Env,
  ns: string,
  nowMs: number,
): Promise<Response> {
  const rate = await checkNsIpRateLimitD1(request, env, nowMs);
  if (!rate.allowed) {
    return jsonResponse(
      429,
      { error: "namespace API rate limit exceeded" },
      { "Retry-After": String(rate.retryAfterSecs) },
    );
  }
  const token = extractBearerToken(request);
  if (!token) {
    return jsonResponse(401, { error: "missing Bearer authorization" });
  }
  const preAuth = await preAuthorizeNamespace(env, ns, token, true, nowMs);
  if (!preAuth.ok) return preAuth.response;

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

  // Count ALL sync_deltas rows including MISSING_R2_KEY_SENTINEL tombstones against maxNsDeltas
  // so repeated R2 write failures cannot grow D1 rows unboundedly.
  const reserved = await env.SYNC_DB.prepare(
    `UPDATE namespaces
     SET next_delta_seq = MAX(next_delta_seq, head_seq) + 1, updated_at_ms = ?
     WHERE namespace_id = ?
       AND (SELECT COUNT(*) FROM sync_deltas WHERE namespace_id = ?) < ?
       AND (COALESCE((SELECT SUM(byte_len) FROM sync_deltas WHERE namespace_id = ? AND r2_key != ?), 0) + checkpoint_bytes + ?) <= ?
     RETURNING next_delta_seq`,
  )
    .bind(
      nowMs,
      ns,
      ns,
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
         (SELECT COUNT(*) FROM sync_deltas WHERE namespace_id = ?) AS cnt,
         COALESCE((SELECT SUM(byte_len) FROM sync_deltas WHERE namespace_id = ? AND r2_key != ?), 0) AS total_bytes,
         checkpoint_bytes
       FROM namespaces
       WHERE namespace_id = ?`,
    )
      .bind(ns, ns, MISSING_R2_KEY_SENTINEL, ns)
      .first<{ cnt: number; total_bytes: number; checkpoint_bytes: number }>();
    if (quotaRow && quotaRow.cnt >= maxNsDeltas) {
      return jsonResponse(429, { error: "namespace delta count quota exceeded" });
    }
    if (
      quotaRow &&
      quotaRow.total_bytes + quotaRow.checkpoint_bytes + deltaBytes.byteLength > maxNsBytes
    ) {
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
    const insertRes = await env.SYNC_DB.prepare(
      `INSERT INTO sync_deltas (namespace_id, seq, r2_key, sha256_hex, byte_len, created_at_ms)
       SELECT ?, ?, ?, ?, ?, ?
       FROM namespaces
       WHERE namespace_id = ? AND compacted_before_seq < ?`,
    )
      .bind(ns, seq, r2Key, digestHex, deltaBytes.byteLength, nowMs, ns, seq)
      .run();
    if (!insertRes.meta || (insertRes.meta.changes ?? 0) === 0) {
      await env.SYNC_BUCKET.delete(r2Key).catch(async (delErr) => {
        console.error("[sync-relay] failed to roll back raced R2 delta blob; queueing retry", {
          r2Key,
          delErr,
        });
        await enqueuePendingR2Deletes(env, [r2Key], nowMs);
      });
      return jsonResponse(409, {
        error: "checkpoint compaction advanced past delta seq; retry push",
        retryable: true,
      });
    }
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
      console.error("[sync-relay] failed to roll back R2 delta blob; queueing retry", {
        r2Key,
        delErr,
      });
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

export async function handlePullDeltas(
  request: Request,
  url: URL,
  env: Env,
  ns: string,
  nowMs: number,
): Promise<Response> {
  const rate = await checkNsIpRateLimitD1(request, env, nowMs);
  if (!rate.allowed) {
    return jsonResponse(
      429,
      { error: "namespace API rate limit exceeded" },
      { "Retry-After": String(rate.retryAfterSecs) },
    );
  }
  const token = extractBearerToken(request);
  if (!token) {
    return jsonResponse(401, { error: "missing Bearer authorization" });
  }
  const auth = await preAuthorizeNamespace(env, ns, token, false, nowMs);
  if (!auth.ok || !auth.row) {
    return auth.ok ? jsonResponse(404, { error: "namespace not found" }) : auth.response;
  }

  const sinceRaw = url.searchParams.get("since_seq") ?? url.searchParams.get("since") ?? "0";
  const sinceSeq = Math.max(0, Number.parseInt(sinceRaw, 10) || 0);
  const limitRaw = url.searchParams.get("limit");
  const limit = Math.min(
    MAX_DELTAS_PER_PULL,
    Math.max(
      1,
      Number.parseInt(limitRaw ?? String(DEFAULT_DELTAS_PER_PULL), 10) || DEFAULT_DELTAS_PER_PULL,
    ),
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
  let hasMore = results.length > limit;
  let nextSinceSeq = sinceSeq;
  let expectedSeq = Math.max(sinceSeq + 1, auth.row.compacted_before_seq + 1);
  let processedRows = 0;

  for (const row of results) {
    if (processedRows >= limit || deltas.length >= limit) {
      hasMore = true;
      break;
    }
    processedRows++;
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
      console.error("[sync-relay] missing R2 delta object during pull", {
        ns,
        seq: row.seq,
        r2Key: row.r2_key,
      });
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

export async function handleGetCheckpoint(
  request: Request,
  env: Env,
  ns: string,
  nowMs: number,
): Promise<Response> {
  const rate = await checkNsIpRateLimitD1(request, env, nowMs);
  if (!rate.allowed) {
    return jsonResponse(
      429,
      { error: "namespace API rate limit exceeded" },
      { "Retry-After": String(rate.retryAfterSecs) },
    );
  }
  const token = extractBearerToken(request);
  if (!token) {
    return jsonResponse(401, { error: "missing Bearer authorization" });
  }
  const auth = await preAuthorizeNamespace(env, ns, token, false, nowMs);
  if (!auth.ok || !auth.row) {
    return auth.ok ? jsonResponse(404, { error: "namespace not found" }) : auth.response;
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

export async function handlePutCheckpoint(
  request: Request,
  url: URL,
  env: Env,
  ns: string,
  nowMs: number,
): Promise<Response> {
  const rate = await checkNsIpRateLimitD1(request, env, nowMs);
  if (!rate.allowed) {
    return jsonResponse(
      429,
      { error: "namespace API rate limit exceeded" },
      { "Retry-After": String(rate.retryAfterSecs) },
    );
  }
  const token = extractBearerToken(request);
  if (!token) {
    return jsonResponse(401, { error: "missing Bearer authorization" });
  }
  const preAuth = await preAuthorizeNamespace(env, ns, token, true, nowMs);
  if (!preAuth.ok) return preAuth.response;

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

  // Align X-Compacted-Through-Seq clamp with aether-sync-server (`meta.head_seq`).
  const throughSeq = Math.min(
    auth.row.head_seq,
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
          console.error("[sync-relay] failed to delete losing checkpoint blob; queueing retry", {
            ckptKey,
            delErr,
          });
          await enqueuePendingR2Deletes(env, [ckptKey], nowMs);
        });
      }
    } catch {
      // D1 unreachable: intentionally leave orphan for GC.
    }
    throw err;
  }

  if (!casUpdate.meta || (casUpdate.meta.changes ?? 0) === 0) {
    let latestEtag: string | null = null;
    try {
      const latest = await env.SYNC_DB.prepare(
        "SELECT checkpoint_r2_key, checkpoint_etag FROM namespaces WHERE namespace_id = ?",
      )
        .bind(ns)
        .first<{ checkpoint_r2_key: string | null; checkpoint_etag: string | null }>();
      latestEtag = latest?.checkpoint_etag ?? null;
      if (latest?.checkpoint_r2_key !== ckptKey) {
        await env.SYNC_BUCKET.delete(ckptKey).catch(async (delErr) => {
          console.error(
            "[sync-relay] failed to delete CAS-conflict checkpoint blob; queueing retry",
            { ckptKey, delErr },
          );
          await enqueuePendingR2Deletes(env, [ckptKey], nowMs);
        });
      }
    } catch {
      // D1 unreachable: intentionally leave orphan for GC.
    }
    if (latestEtag !== null) {
      return jsonResponse(
        412,
        { error: "concurrent checkpoint CAS conflict", currentEtag: latestEtag },
        { ETag: latestEtag },
      );
    }
    return jsonResponse(412, { error: "concurrent checkpoint CAS conflict" });
  }

  // Defer deleting the superseded checkpoint key until after CHECKPOINT_DELETE_GRACE_MS
  // so concurrent GET requests that read the previous key before CAS do not receive 404.
  if (previousKey && previousKey !== ckptKey) {
    await enqueuePendingR2Deletes(env, [previousKey], nowMs + CHECKPOINT_DELETE_GRACE_MS);
  }

  const { results: toPrune } = await env.SYNC_DB.prepare(
    "SELECT seq, r2_key FROM sync_deltas WHERE namespace_id = ? AND seq <= ?",
  )
    .bind(ns, throughSeq)
    .all<{ seq: number; r2_key: string }>();

  if (toPrune.length > 0) {
    // Defer deleting pruned delta R2 blobs until after CHECKPOINT_DELETE_GRACE_MS
    // so concurrent GET /deltas readers that already read D1 metadata do not hit 404.
    await enqueuePendingR2Deletes(
      env,
      toPrune.map((d) => d.r2_key),
      nowMs + CHECKPOINT_DELETE_GRACE_MS,
    );
    await env.SYNC_DB.prepare("DELETE FROM sync_deltas WHERE namespace_id = ? AND seq <= ?")
      .bind(ns, throughSeq)
      .run();
  }
  await sweepPendingR2Deletes(env, nowMs);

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
