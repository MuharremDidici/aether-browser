import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

import worker from "../src/index.ts";

const __dirname = dirname(fileURLToPath(import.meta.url));
const SCHEMA_SQL = readFileSync(join(__dirname, "..", "schema.sql"), "utf8");

/**
 * In-memory R2Bucket shim for testing Sync v2 relay logic without Wrangler.
 */
class MockR2Bucket {
  constructor() {
    this.objects = new Map();
    this.putLog = [];
    this.deleteLog = [];
  }

  async get(key) {
    const entry = this.objects.get(key);
    if (!entry) return null;
    const bytes = new Uint8Array(entry.bytes);
    return {
      body: new ReadableStream({
        start(controller) {
          controller.enqueue(bytes);
          controller.close();
        },
      }),
      async arrayBuffer() {
        return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
      },
    };
  }

  async put(key, value, options) {
    let bytes;
    if (value instanceof ArrayBuffer) {
      bytes = new Uint8Array(value.slice(0));
    } else if (ArrayBuffer.isView(value)) {
      bytes = new Uint8Array(value.buffer.slice(value.byteOffset, value.byteOffset + value.byteLength));
    } else if (typeof value === "string") {
      bytes = new TextEncoder().encode(value);
    } else {
      bytes = new Uint8Array(0);
    }
    this.objects.set(key, { bytes, customMetadata: options?.customMetadata ?? {} });
    this.putLog.push(key);
    return { key };
  }

  async delete(keys) {
    const list = Array.isArray(keys) ? keys : [keys];
    for (const k of list) {
      this.objects.delete(k);
      this.deleteLog.push(k);
    }
  }
}

/**
 * Real SQLite (node:sqlite) D1Database shim initialized from schema.sql,
 * with an optional per-query hook for deterministic concurrency & fault injection.
 */
class MockD1Database {
  constructor(hook = null) {
    this.db = new DatabaseSync(":memory:");
    this.db.exec(SCHEMA_SQL);
    this.hook = hook;
  }

  prepare(query) {
    const db = this.db;
    const self = this;
    const makeStmt = (boundValues) => ({
      bind(...values) {
        return makeStmt(values);
      },
      async first() {
        const res = await this.all();
        return res.results[0] ?? null;
      },
      async run() {
        if (self.hook) {
          const override = await self.hook({ op: "run", query, values: boundValues, db });
          if (override !== undefined) return override;
        }
        const stmt = db.prepare(query);
        const info = stmt.run(...boundValues);
        return { results: [], success: true, meta: { changes: Number(info.changes ?? 0) } };
      },
      async all() {
        if (self.hook) {
          const override = await self.hook({ op: "all", query, values: boundValues, db });
          if (override !== undefined) return override;
        }
        const stmt = db.prepare(query);
        const rows = stmt.all(...boundValues).map((row) => ({ ...row }));
        return { results: rows, success: true, meta: { changes: rows.length } };
      },
    });
    return makeStmt([]);
  }
}

function makeEnv(overrides = {}, hook = null) {
  return {
    SYNC_BUCKET: new MockR2Bucket(),
    SYNC_DB: new MockD1Database(hook),
    SYNC_HMAC_PEPPER: "test-pepper-secret-0123456789abcdef",
    ...overrides,
  };
}

function makeTrackedStreamRequest(url, method, headers, payloadBytes) {
  let streamReadCalled = false;
  const stream = new ReadableStream(
    {
      pull(controller) {
        streamReadCalled = true;
        controller.enqueue(payloadBytes);
        controller.close();
      },
    },
    { highWaterMark: 0 },
  );
  const req = new Request(url, {
    method,
    headers,
    body: stream,
    duplex: "half",
  });
  return { req, wasRead: () => streamReadCalled || req.bodyUsed };
}

test("P1: checkpoint uses unique per-version R2 keys and prevents ABA same-hash delete race", async () => {
  const env = makeEnv();
  const ns = "ns_aba_test_01";
  const headers = { Authorization: "Bearer test-token-aba" };
  const payloadA = new TextEncoder().encode("identical-checkpoint-payload-A");
  const payloadB = new TextEncoder().encode("different-checkpoint-payload-B");

  // Upload v1 (payload A)
  const r1 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/checkpoint`, {
      method: "PUT",
      headers,
      body: payloadA,
    }),
    env,
  );
  assert.equal(r1.status, 200);
  const etag1 = r1.headers.get("ETag");
  assert.ok(etag1);
  const key1 = env.SYNC_BUCKET.putLog[0];
  assert.match(key1, /^checkpoints\/ns_aba_test_01\/\d+-[0-9a-f-]{36}\.bin$/);

  // Upload v2 (payload B)
  const r2 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/checkpoint`, {
      method: "PUT",
      headers: { ...headers, "If-Match": etag1 },
      body: payloadB,
    }),
    env,
  );
  assert.equal(r2.status, 200);
  const etag2 = r2.headers.get("ETag");
  const key2 = env.SYNC_BUCKET.putLog[1];
  assert.notEqual(key2, key1);

  // Upload v3 (payload A again — identical hash to v1!)
  const r3 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/checkpoint`, {
      method: "PUT",
      headers: { ...headers, "If-Match": etag2 },
      body: payloadA,
    }),
    env,
  );
  assert.equal(r3.status, 200);
  const key3 = env.SYNC_BUCKET.putLog[2];
  // Must NOT reuse key1 even though payload hash is identical!
  assert.notEqual(key3, key1);
  assert.notEqual(key3, key2);
  assert.ok(env.SYNC_BUCKET.objects.has(key3));
  // Superseded key2 is retained in R2 during the grace window and queued in pending_r2_deletes.
  assert.ok(env.SYNC_BUCKET.objects.has(key2));
  const queuedKeys = env.SYNC_DB.db
    .prepare("SELECT r2_key FROM pending_r2_deletes")
    .all()
    .map((r) => r.r2_key);
  assert.ok(queuedKeys.includes(key2));

  // GET checkpoint still returns payloadA cleanly
  const getResp = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/checkpoint`, { method: "GET", headers }),
    env,
  );
  assert.equal(getResp.status, 200);
  assert.deepEqual(new Uint8Array(await getResp.arrayBuffer()), payloadA);
});

test("P1: checkpoint catch(err) queries D1 before deleting and leaves orphan when D1 is unreachable or already committed", async () => {
  // Case A: D1 commits the CAS UPDATE, then throws a transient network error -> follow-up SELECT sees ckptKey -> MUST NOT delete ckptKey!
  let commitThenThrow = true;
  const envCommitThrow = makeEnv({}, ({ op, query, values, db }) => {
    if (op === "run" && commitThenThrow && query.includes("SET checkpoint_etag = ?")) {
      commitThenThrow = false;
      db.prepare(query).run(...values);
      throw new Error("D1 transient network timeout after commit");
    }
    return undefined;
  });

  await assert.rejects(
    worker.fetch(
      new Request("https://sync.example/v2/ns/ns_d1_commit_throw/checkpoint", {
        method: "PUT",
        headers: { Authorization: "Bearer tok-1" },
        body: new TextEncoder().encode("committed-checkpoint"),
      }),
      envCommitThrow,
    ),
    /transient network timeout/,
  );
  const committedKey = envCommitThrow.SYNC_BUCKET.putLog[0];
  assert.ok(
    envCommitThrow.SYNC_BUCKET.objects.has(committedKey),
    "committed R2 checkpoint must NOT be deleted when D1 confirms it is active",
  );

  // Case B: D1 is completely unreachable on UPDATE AND follow-up SELECT -> MUST leave orphan in R2 for GC!
  let failAllD1AfterAuth = false;
  const envUnreachable = makeEnv({}, ({ query }) => {
    if (query.includes("SET checkpoint_etag = ?")) {
      failAllD1AfterAuth = true;
      throw new Error("D1 unreachable");
    }
    if (failAllD1AfterAuth && query.includes("SELECT checkpoint_r2_key FROM namespaces")) {
      throw new Error("D1 still unreachable");
    }
    return undefined;
  });

  await assert.rejects(
    worker.fetch(
      new Request("https://sync.example/v2/ns/ns_d1_unreachable/checkpoint", {
        method: "PUT",
        headers: { Authorization: "Bearer tok-2" },
        body: new TextEncoder().encode("orphan-safe-checkpoint"),
      }),
      envUnreachable,
    ),
    /D1 unreachable/,
  );
  const orphanKey = envUnreachable.SYNC_BUCKET.putLog[0];
  assert.ok(
    envUnreachable.SYNC_BUCKET.objects.has(orphanKey),
    "when D1 is unreachable, ckptKey must be left as orphan for GC instead of blindly deleted",
  );

  // Case C: D1 fails BEFORE committing and follow-up SELECT confirms another/null key -> DOES clean up ckptKey!
  const envCleanFail = makeEnv({}, ({ op, query }) => {
    if (op === "run" && query.includes("SET checkpoint_etag = ?")) {
      throw new Error("D1 write rejected before commit");
    }
    return undefined;
  });

  await assert.rejects(
    worker.fetch(
      new Request("https://sync.example/v2/ns/ns_d1_clean_fail/checkpoint", {
        method: "PUT",
        headers: { Authorization: "Bearer tok-3" },
        body: new TextEncoder().encode("uncommitted-checkpoint"),
      }),
      envCleanFail,
    ),
    /write rejected/,
  );
  const rejectedKey = envCleanFail.SYNC_BUCKET.putLog[0];
  assert.ok(
    !envCleanFail.SYNC_BUCKET.objects.has(rejectedKey),
    "uncommitted ckptKey should be deleted when D1 confirms a different/null active key",
  );
});

test("P2: authorizeNamespace runs BEFORE buffering bodies in pushDelta, putCheckpoint, and postSendTab", async () => {
  const env = makeEnv({ SYNC_CAPABILITY_SECRET: "closed-cap-secret-xyz" });
  const bigChunk = new Uint8Array(1024).fill(0x55);

  for (const [method, path, contentType] of [
    ["POST", "/v2/ns/ns_auth_first/deltas", "application/octet-stream"],
    ["PUT", "/v2/ns/ns_auth_first/checkpoint", "application/octet-stream"],
    ["POST", "/v2/ns/ns_auth_first/send-tab", "application/json"],
  ]) {
    // Missing Bearer -> 401 without reading body
    const tMissing = makeTrackedStreamRequest(
      `https://sync.example${path}`,
      method,
      { "Content-Type": contentType },
      bigChunk,
    );
    const rMissing = await worker.fetch(tMissing.req, env);
    assert.equal(rMissing.status, 401, `${method} ${path} missing auth`);
    assert.equal(tMissing.wasRead(), false, `${method} ${path} must not read body on 401`);

    // Invalid capability Bearer -> 403 without reading body
    const tBad = makeTrackedStreamRequest(
      `https://sync.example${path}`,
      method,
      { Authorization: "Bearer wrong-cap-token", "Content-Type": contentType },
      bigChunk,
    );
    const rBad = await worker.fetch(tBad.req, env);
    assert.equal(rBad.status, 403, `${method} ${path} bad auth`);
    assert.equal(tBad.wasRead(), false, `${method} ${path} must not read body on 403`);
  }

  // Open mode existing namespace: wrong Bearer -> 403 without reading body, and stale If-Match -> 412 without reading body
  const openEnv = makeEnv();
  const seed = await worker.fetch(
    new Request("https://sync.example/v2/ns/ns_open_auth_first/checkpoint", {
      method: "PUT",
      headers: { Authorization: "Bearer owner-tok" },
      body: new TextEncoder().encode("ckpt-1"),
    }),
    openEnv,
  );
  assert.equal(seed.status, 200);

  const tWrongOwner = makeTrackedStreamRequest(
    "https://sync.example/v2/ns/ns_open_auth_first/checkpoint",
    "PUT",
    { Authorization: "Bearer attacker-tok" },
    bigChunk,
  );
  const rWrongOwner = await worker.fetch(tWrongOwner.req, openEnv);
  assert.equal(rWrongOwner.status, 403);
  assert.equal(tWrongOwner.wasRead(), false);

  const tStaleIfMatch = makeTrackedStreamRequest(
    "https://sync.example/v2/ns/ns_open_auth_first/checkpoint",
    "PUT",
    { Authorization: "Bearer owner-tok", "If-Match": '"stale-etag"' },
    bigChunk,
  );
  const rStale = await worker.fetch(tStaleIfMatch.req, openEnv);
  assert.equal(rStale.status, 412);
  assert.equal(tStaleIfMatch.wasRead(), false);
});

test("P2: pairing concurrent 3rd-attempt lock race cannot write or read a locked room, and seq/cap are atomic", async () => {
  // 1. Atomic seq 1..16 + cap at 16
  const env = makeEnv({ PAIR_CREATE_PER_IP_LIMIT: "100" });
  const createResp = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "CF-Connecting-IP": "198.51.100.1", "Content-Type": "application/json" },
      body: JSON.stringify({ payloadB64: "init-msg-1" }),
    }),
    env,
  );
  assert.equal(createResp.status, 201);
  const createJson = await createResp.json();
  const { roomId, roomToken } = createJson;
  assert.equal(createJson.pairingCode, undefined, "server must never generate or return pairingCode");
  assert.ok(typeof roomToken === "string" && roomToken.length >= 64);

  // Legacy X-Pairing-Code header and pairingCode body field must be rejected
  const legacyHdrResp = await worker.fetch(
    new Request(`https://sync.example/v2/pair/${roomId}/msg`, {
      method: "GET",
      headers: { "X-Pairing-Code": "AE7H9R" },
    }),
    env,
  );
  assert.equal(legacyHdrResp.status, 400);

  const legacyBodyResp = await worker.fetch(
    new Request(`https://sync.example/v2/pair/${roomId}/msg`, {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Pairing-Token": roomToken },
      body: JSON.stringify({ pairingCode: "AE7H9R", payloadB64: "legacy" }),
    }),
    env,
  );
  assert.equal(legacyBodyResp.status, 400);

  for (let expectedSeq = 2; expectedSeq <= 16; expectedSeq++) {
    const r = await worker.fetch(
      new Request(`https://sync.example/v2/pair/${roomId}/msg`, {
        method: "POST",
        headers: { "Content-Type": "application/json", "X-Pairing-Token": roomToken },
        body: JSON.stringify({ payloadB64: `msg-${expectedSeq}` }),
      }),
      env,
    );
    assert.equal(r.status, 201);
    const body = await r.json();
    assert.equal(body.seq, expectedSeq);
  }

  // 17th message rejected atomically with 429 mailbox full
  const r17 = await worker.fetch(
    new Request(`https://sync.example/v2/pair/${roomId}/msg`, {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Pairing-Token": roomToken },
      body: JSON.stringify({ payloadB64: "msg-17-overflow" }),
    }),
    env,
  );
  assert.equal(r17.status, 429);

  // DELETE /v2/pair/:room_id consumes room and removes messages explicitly
  const delResp = await worker.fetch(
    new Request(`https://sync.example/v2/pair/${roomId}`, {
      method: "DELETE",
      headers: { "X-Pairing-Token": roomToken },
    }),
    env,
  );
  assert.equal(delResp.status, 200);
  const leftoverMsgs = env.SYNC_DB.db
    .prepare("SELECT COUNT(*) AS cnt FROM pairing_messages WHERE room_id = ?")
    .get(roomId);
  assert.equal(leftoverMsgs.cnt, 0);

  // Concurrent Promise.all posts (20 writers) -> strictly 16 succeed with unique seq 1..16, 4 get 429, zero 500s
  const concCreate = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "CF-Connecting-IP": "198.51.100.4" },
    }),
    env,
  );
  const { roomId: concRoomId, roomToken: concToken } = await concCreate.json();
  const concResps = await Promise.all(
    Array.from({ length: 20 }, (_, i) =>
      worker.fetch(
        new Request(`https://sync.example/v2/pair/${concRoomId}/msg`, {
          method: "POST",
          headers: { "Content-Type": "application/json", "X-Pairing-Token": concToken },
          body: JSON.stringify({ payloadB64: `conc-pair-${i}` }),
        }),
        env,
      ),
    ),
  );
  const concCreated = [];
  let concCapped = 0;
  for (const r of concResps) {
    if (r.status === 201) {
      concCreated.push((await r.json()).seq);
    } else {
      assert.equal(r.status, 429);
      concCapped++;
    }
  }
  assert.equal(concCreated.length, 16);
  assert.equal(concCapped, 4);
  assert.deepEqual(
    [...concCreated].sort((a, b) => a - b),
    Array.from({ length: 16 }, (_, i) => i + 1),
  );

  // 2. Simulate exact race: valid POST passes verifyRoomAndToken SELECT, then a 3rd wrong attempt locks room before INSERT runs!
  let injectLockBeforeInsert = false;
  let injectLockBeforeGet = false;
  const raceEnv = makeEnv({ PAIR_CREATE_PER_IP_LIMIT: "100" }, ({ query, db }) => {
    if (injectLockBeforeInsert && query.includes("INSERT INTO pairing_messages")) {
      injectLockBeforeInsert = false;
      db.prepare("UPDATE pairing_rooms SET failed_attempts = 3, locked = 1 WHERE room_id = ?").run(
        raceRoomId,
      );
      db.prepare("DELETE FROM pairing_messages WHERE room_id = ?").run(raceRoomId);
    }
    if (injectLockBeforeGet && query.includes("LEFT JOIN pairing_messages")) {
      injectLockBeforeGet = false;
      // Lock the room BEFORE deleting messages to prove GET does not leak pre-delete rows!
      db.prepare("UPDATE pairing_rooms SET failed_attempts = 3, locked = 1 WHERE room_id = ?").run(
        raceRoom2Id,
      );
    }
    return undefined;
  });

  const rc1 = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "CF-Connecting-IP": "198.51.100.2" },
    }),
    raceEnv,
  );
  const { roomId: raceRoomId, roomToken: raceToken } = await rc1.json();

  injectLockBeforeInsert = true;
  const racedPost = await worker.fetch(
    new Request(`https://sync.example/v2/pair/${raceRoomId}/msg`, {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Pairing-Token": raceToken },
      body: JSON.stringify({ payloadB64: "should-never-land-in-locked-room" }),
    }),
    raceEnv,
  );
  assert.equal(racedPost.status, 429);
  const msgCount = raceEnv.SYNC_DB.db
    .prepare("SELECT COUNT(*) AS cnt FROM pairing_messages WHERE room_id = ?")
    .get(raceRoomId);
  assert.equal(msgCount.cnt, 0, "no message may be written into a locked pairing room");

  // Also test GET race (room locked right after verifyRoomAndToken SELECT, even before DELETE runs)
  const rc2 = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "CF-Connecting-IP": "198.51.100.3", "Content-Type": "application/json" },
      body: JSON.stringify({ payloadB64: "secret-before-lock" }),
    }),
    raceEnv,
  );
  const { roomId: raceRoom2Id, roomToken: raceToken2 } = await rc2.json();

  injectLockBeforeGet = true;
  const racedGet = await worker.fetch(
    new Request(`https://sync.example/v2/pair/${raceRoom2Id}/msg`, {
      method: "GET",
      headers: { "X-Pairing-Token": raceToken2 },
    }),
    raceEnv,
  );
  assert.equal(racedGet.status, 429);
});

test("P2: POST /v2/pair/create enforces active room cap and rate limiting", async () => {
  // 1. Active room cap (MAX_ACTIVE_PAIR_ROOMS = 2)
  const envCap = makeEnv({
    MAX_ACTIVE_PAIR_ROOMS: "2",
    PAIR_CREATE_RATE_LIMIT: "100",
    PAIR_CREATE_PER_IP_LIMIT: "100",
  });
  for (let i = 0; i < 2; i++) {
    const r = await worker.fetch(
      new Request("https://sync.example/v2/pair/create", {
        method: "POST",
        headers: { "CF-Connecting-IP": `203.0.113.${i + 1}` },
      }),
      envCap,
    );
    assert.equal(r.status, 201);
  }
  const capped = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "CF-Connecting-IP": "203.0.113.99" },
    }),
    envCap,
  );
  assert.equal(capped.status, 429);

  // Expire existing rooms -> cap is reclaimed automatically
  envCap.SYNC_DB.db.prepare("UPDATE pairing_rooms SET expires_at_ms = 1").run();
  const afterExpiry = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "CF-Connecting-IP": "203.0.113.100" },
    }),
    envCap,
  );
  assert.equal(afterExpiry.status, 201);

  // 2. Per-IP hashed-key D1 rate limit (no raw IP stored, no single-actor global lockout)
  const envIpRate = makeEnv({
    MAX_ACTIVE_PAIR_ROOMS: "100",
    PAIR_CREATE_PER_IP_LIMIT: "2",
  });
  const ipHeaders = { "CF-Connecting-IP": "192.0.2.77" };
  assert.equal(
    (await worker.fetch(new Request("https://sync.example/v2/pair/create", { method: "POST", headers: ipHeaders }), envIpRate)).status,
    201,
  );
  assert.equal(
    (await worker.fetch(new Request("https://sync.example/v2/pair/create", { method: "POST", headers: ipHeaders }), envIpRate)).status,
    201,
  );
  const ipThrottled = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", { method: "POST", headers: ipHeaders }),
    envIpRate,
  );
  assert.equal(ipThrottled.status, 429);
  assert.ok(ipThrottled.headers.get("Retry-After"));

  // Distinct IP is NOT starved/locked out by 192.0.2.77 exhausting its per-IP quota!
  const otherIpResp = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "CF-Connecting-IP": "198.51.100.88" },
    }),
    envIpRate,
  );
  assert.equal(otherIpResp.status, 201);

  // Verify raw IP addresses are NEVER stored in D1 pair_rate_limits (2 per-IP + 1 global bucket)
  const rateRows = envIpRate.SYNC_DB.db.prepare("SELECT ip_hash FROM pair_rate_limits").all();
  assert.equal(rateRows.length, 3);
  for (const row of rateRows) {
    assert.ok(!String(row.ip_hash).includes("192.0.2.77"));
    assert.ok(!String(row.ip_hash).includes("198.51.100.88"));
    assert.match(String(row.ip_hash), /^[0-9a-f]{64}$/);
  }
});

test("P2: SendTab ?consume=true is atomic via DELETE ... RETURNING and also safe on fallback", async () => {
  const env = makeEnv();
  const ns = "ns_sendtab_atomic_01";
  const headers = { Authorization: "Bearer sendtab-tok", "Content-Type": "application/json" };

  for (const id of ["tab-1", "tab-2", "tab-3"]) {
    const r = await worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/send-tab`, {
        method: "POST",
        headers,
        body: JSON.stringify({ id, targetDeviceId: "dev-phone", encryptedPayloadB64: "abc" }),
      }),
      env,
    );
    assert.equal(r.status, 201);
  }

  // First consume atomically claims all 3 in ascending seq order
  const c1 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/send-tab?target_device_id=dev-phone&consume=true`, {
      method: "GET",
      headers: { Authorization: "Bearer sendtab-tok" },
    }),
    env,
  );
  assert.equal(c1.status, 200);
  const c1Body = await c1.json();
  assert.deepEqual(
    c1Body.items.map((i) => i.id),
    ["tab-1", "tab-2", "tab-3"],
  );

  // Second consumer receives zero duplicates
  const c2 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/send-tab?target_device_id=dev-phone&consume=true`, {
      method: "GET",
      headers: { Authorization: "Bearer sendtab-tok" },
    }),
    env,
  );
  assert.equal(c2.status, 200);
  assert.equal((await c2.json()).items.length, 0);

  // Verify broadcast rows (targetDeviceId = null) are NOT deleted by consume=true!
  for (const id of ["bcast-1", "bcast-2"]) {
    await worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/send-tab`, {
        method: "POST",
        headers,
        body: JSON.stringify({ id, encryptedPayloadB64: "bcast" }),
      }),
      env,
    );
  }
  const bc1 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/send-tab?target_device_id=dev-a&consume=true`, {
      method: "GET",
      headers: { Authorization: "Bearer sendtab-tok" },
    }),
    env,
  );
  assert.deepEqual(
    (await bc1.json()).items.map((i) => i.id),
    ["bcast-1", "bcast-2"],
  );
  const bc2 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/send-tab?target_device_id=dev-b&consume=true`, {
      method: "GET",
      headers: { Authorization: "Bearer sendtab-tok" },
    }),
    env,
  );
  assert.deepEqual(
    (await bc2.json()).items.map((i) => i.id),
    ["bcast-1", "bcast-2"],
  );

  // Verify targeted concurrent Promise.all consumers never receive duplicate items
  for (const id of ["conc-1", "conc-2", "conc-3", "conc-4"]) {
    await worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/send-tab`, {
        method: "POST",
        headers,
        body: JSON.stringify({ id, targetDeviceId: "dev-shared", encryptedPayloadB64: "conc" }),
      }),
      env,
    );
  }
  const [cr1, cr2, cr3] = await Promise.all([
    worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/send-tab?target_device_id=dev-shared&consume=true`, {
        method: "GET",
        headers: { Authorization: "Bearer sendtab-tok" },
      }),
      env,
    ),
    worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/send-tab?target_device_id=dev-shared&consume=true`, {
        method: "GET",
        headers: { Authorization: "Bearer sendtab-tok" },
      }),
      env,
    ),
    worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/send-tab?target_device_id=dev-shared&consume=true`, {
        method: "GET",
        headers: { Authorization: "Bearer sendtab-tok" },
      }),
      env,
    ),
  ]);
  const allConsumedIds = [
    ...(await cr1.json()).items.filter((i) => i.targetDeviceId === "dev-shared"),
    ...(await cr2.json()).items.filter((i) => i.targetDeviceId === "dev-shared"),
    ...(await cr3.json()).items.filter((i) => i.targetDeviceId === "dev-shared"),
  ].map((i) => i.id);
  assert.deepEqual(allConsumedIds.sort(), ["conc-1", "conc-2", "conc-3", "conc-4"]);

  // Verify fallback path when DELETE ... RETURNING throws syntax error
  const fallbackEnv = makeEnv({}, ({ query }) => {
    if (query.includes("DELETE FROM send_tab_inbox") && query.includes("RETURNING")) {
      throw new Error('near "RETURNING": syntax error');
    }
    return undefined;
  });
  await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/send-tab`, {
      method: "POST",
      headers,
      body: JSON.stringify({ id: "fallback-tab-1", targetDeviceId: "dev-fb", encryptedPayloadB64: "xyz" }),
    }),
    fallbackEnv,
  );
  const f1 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/send-tab?target_device_id=dev-fb&consume=true`, {
      method: "GET",
      headers: { Authorization: "Bearer sendtab-tok" },
    }),
    fallbackEnv,
  );
  assert.equal(f1.status, 200);
  assert.deepEqual(
    (await f1.json()).items.map((i) => i.id),
    ["fallback-tab-1"],
  );
  const f2 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/send-tab?target_device_id=dev-fb&consume=true`, {
      method: "GET",
      headers: { Authorization: "Bearer sendtab-tok" },
    }),
    fallbackEnv,
  );
  assert.equal((await f2.json()).items.length, 0);
});

test("P2: MAX_OPEN_NAMESPACES evicts idle abandoned namespaces and reclaims R2 blobs instead of wedging open mode", async () => {
  const env = makeEnv({
    MAX_OPEN_NAMESPACES: "2",
    OPEN_NAMESPACE_IDLE_TTL_SECS: "60",
  });

  // Create 2 open namespaces with delta + checkpoint R2 objects
  for (const ns of ["ns_open_01", "ns_open_02"]) {
    const push = await worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/deltas`, {
        method: "POST",
        headers: { Authorization: `Bearer tok-${ns}` },
        body: new TextEncoder().encode(`delta-${ns}`),
      }),
      env,
    );
    assert.equal(push.status, 201);
  }
  const ckpt = await worker.fetch(
    new Request("https://sync.example/v2/ns/ns_open_01/checkpoint?through_seq=0", {
      method: "PUT",
      headers: { Authorization: "Bearer tok-ns_open_01" },
      body: new TextEncoder().encode("ckpt-ns_open_01"),
    }),
    env,
  );
  assert.equal(ckpt.status, 200);

  // While both namespaces are active (within 60s idle TTL), a 3rd namespace returns 429
  const blocked = await worker.fetch(
    new Request("https://sync.example/v2/ns/ns_open_03/deltas", {
      method: "POST",
      headers: { Authorization: "Bearer tok-ns_open_03" },
      body: new TextEncoder().encode("delta-3"),
    }),
    env,
  );
  assert.equal(blocked.status, 429);

  // Age ns_open_01 past the 60s idle TTL while keeping ns_open_02 fresh
  const staleTs = Date.now() - 120_000;
  env.SYNC_DB.db
    .prepare("UPDATE namespaces SET updated_at_ms = ? WHERE namespace_id = ?")
    .run(staleTs, "ns_open_01");

  const r2KeysBefore = [...env.SYNC_BUCKET.objects.keys()];
  assert.ok(r2KeysBefore.some((k) => k.includes("ns_open_01")));

  // Now ns_open_03 succeeds by evicting abandoned ns_open_01 and cleaning its R2 objects!
  const reclaimed = await worker.fetch(
    new Request("https://sync.example/v2/ns/ns_open_03/deltas", {
      method: "POST",
      headers: { Authorization: "Bearer tok-ns_open_03" },
      body: new TextEncoder().encode("delta-3-ok"),
    }),
    env,
  );
  assert.equal(reclaimed.status, 201);

  const r2KeysAfter = [...env.SYNC_BUCKET.objects.keys()];
  assert.ok(
    !r2KeysAfter.some((k) => k.includes("ns_open_01")),
    "evicted idle namespace R2 blobs (deltas + checkpoint) must be deleted",
  );
  assert.ok(r2KeysAfter.some((k) => k.includes("ns_open_02")), "active namespace must survive");
  assert.ok(r2KeysAfter.some((k) => k.includes("ns_open_03")), "newly created namespace must exist");
});

test("SYNC-02 & SYNC-06: nosniff on GET /checkpoint, 405 methods, JSON delta cap, and MAX(seq) compaction", async () => {
  const env = makeEnv({ MAX_DELTA_BYTES: "64" });
  const ns = "ns_hardening_01";
  const headers = { Authorization: "Bearer tok-hard" };

  // 405 Method Not Allowed on known routes
  const m1 = await worker.fetch(new Request("https://sync.example/health", { method: "POST" }), env);
  assert.equal(m1.status, 405);
  const m2 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas`, { method: "DELETE", headers }),
    env,
  );
  assert.equal(m2.status, 405);

  // Near-cap JSON-wrapped delta (64 raw bytes -> 88 base64 chars + JSON wrapper > 64 bytes) succeeds
  const raw64 = new Uint8Array(64).fill(0x42);
  const b64 = Buffer.from(raw64).toString("base64");
  const jsonOk = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas`, {
      method: "POST",
      headers: { ...headers, "Content-Type": "application/json" },
      body: JSON.stringify({ payloadB64: b64 }),
    }),
    env,
  );
  assert.equal(jsonOk.status, 201);
  assert.equal((await jsonOk.json()).seq, 1);

  // 65 decoded bytes inside JSON wrapper rejected with 413
  const b64TooBig = Buffer.from(new Uint8Array(65).fill(0x43)).toString("base64");
  const jsonTooBig = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas`, {
      method: "POST",
      headers: { ...headers, "Content-Type": "application/json" },
      body: JSON.stringify({ payloadB64: b64TooBig }),
    }),
    env,
  );
  assert.equal(jsonTooBig.status, 413);

  // Artificially inflate namespaces.head_seq past MAX(sync_deltas.seq) -> checkpoint throughSeq aligns with meta.head_seq (matching aether-sync-server)
  env.SYNC_DB.db
    .prepare("UPDATE namespaces SET head_seq = 5 WHERE namespace_id = ?")
    .run(ns);
  const putCkpt = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/checkpoint`, {
      method: "PUT",
      headers: { ...headers, "X-Compacted-Through-Seq": "99" },
      body: new TextEncoder().encode("ckpt-blob"),
    }),
    env,
  );
  assert.equal(putCkpt.status, 200);
  assert.equal((await putCkpt.json()).compactedThroughSeq, 5);

  const getCkpt = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/checkpoint`, { method: "GET", headers }),
    env,
  );
  assert.equal(getCkpt.status, 200);
  assert.equal(getCkpt.headers.get("X-Content-Type-Options"), "nosniff");
});

test("SYNC-09: broadcast send-tab rows older than 7 days are pruned while fresh broadcasts survive consume=true", async () => {
  const env = makeEnv();
  const ns = "ns_bcast_ttl_01";
  const headers = { Authorization: "Bearer tok-bcast", "Content-Type": "application/json" };

  for (const id of ["old-bcast", "fresh-bcast"]) {
    const r = await worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/send-tab`, {
        method: "POST",
        headers,
        body: JSON.stringify({ id, encryptedPayloadB64: id }),
      }),
      env,
    );
    assert.equal(r.status, 201);
  }

  const eightDaysAgo = Date.now() - 8 * 24 * 60 * 60 * 1000;
  env.SYNC_DB.db
    .prepare("UPDATE send_tab_inbox SET created_at_ms = ? WHERE namespace_id = ? AND item_id = ?")
    .run(eightDaysAgo, ns, "old-bcast");

  const r1 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/send-tab?target_device_id=dev-a&consume=true`, {
      method: "GET",
      headers: { Authorization: "Bearer tok-bcast" },
    }),
    env,
  );
  assert.equal(r1.status, 200);
  assert.deepEqual(
    (await r1.json()).items.map((i) => i.id),
    ["fresh-bcast"],
  );

  // Confirm expired broadcast was pruned from D1 while fresh broadcast survived consume=true.
  const remaining = env.SYNC_DB.db
    .prepare("SELECT item_id FROM send_tab_inbox WHERE namespace_id = ? ORDER BY seq ASC")
    .all(ns)
    .map((row) => row.item_id);
  assert.deepEqual(remaining, ["fresh-bcast"]);

  // Second device still receives the fresh broadcast.
  const r2 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/send-tab?target_device_id=dev-b&consume=true`, {
      method: "GET",
      headers: { Authorization: "Bearer tok-bcast" },
    }),
    env,
  );
  assert.deepEqual(
    (await r2.json()).items.map((i) => i.id),
    ["fresh-bcast"],
  );
});

test("SEC-04: GET /deltas enforces cumulative raw byte cap with hasMore + nextSinceSeq pagination", async () => {
  const env = makeEnv({ MAX_PULL_RAW_BYTES: "150", MAX_DELTA_BYTES: "1024" });
  const ns = "ns_pull_byte_cap_01";
  const headers = { Authorization: "Bearer tok-cap" };

  for (let i = 0; i < 4; i++) {
    const body = new Uint8Array(64).fill(i + 1);
    const r = await worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/deltas`, {
        method: "POST",
        headers,
        body,
      }),
      env,
    );
    assert.equal(r.status, 201);
  }

  // Page 1: 64 + 64 = 128 <= 150; 3rd delta would push to 192 > 150
  const p1Res = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas?since_seq=0&limit=500`, {
      method: "GET",
      headers,
    }),
    env,
  );
  assert.equal(p1Res.status, 200);
  const p1 = await p1Res.json();
  assert.equal(p1.deltas.length, 2);
  assert.equal(p1.hasMore, true);
  assert.equal(p1.nextSinceSeq, 2);

  // Page 2: remaining 2 deltas
  const p2Res = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas?since_seq=${p1.nextSinceSeq}&limit=500`, {
      method: "GET",
      headers,
    }),
    env,
  );
  assert.equal(p2Res.status, 200);
  const p2 = await p2Res.json();
  assert.deepEqual(
    p2.deltas.map((d) => d.seq),
    [3, 4],
  );
  assert.equal(p2.hasMore, false);
  assert.equal(p2.nextSinceSeq, 4);
});

test("SEC-05: invalid push/checkpoint/send-tab requests never insert D1 namespace rows, and quotas/rate limits apply", async () => {
  const env = makeEnv({
    MAX_NS_DELTAS: "2",
    MAX_NS_BYTES: "150",
    NS_RATE_PER_IP_LIMIT: "10",
  });
  const ns = "ns_no_insert_01";
  const headers = { Authorization: "Bearer tok-valid" };

  // Empty delta -> 400, zero namespace row created
  const emptyDelta = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas`, { method: "POST", headers, body: new Uint8Array(0) }),
    env,
  );
  assert.equal(emptyDelta.status, 400);

  // Bad JSON delta -> 400, zero namespace row created
  const badJsonDelta = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas`, {
      method: "POST",
      headers: { ...headers, "Content-Type": "application/json" },
      body: "{bad",
    }),
    env,
  );
  assert.equal(badJsonDelta.status, 400);

  // Bad If-Match on checkpoint -> 412, zero namespace row created
  const badIfMatch = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/checkpoint`, {
      method: "PUT",
      headers: { ...headers, "If-Match": "\"nope\"" },
      body: new TextEncoder().encode("ckpt"),
    }),
    env,
  );
  assert.equal(badIfMatch.status, 412);

  // Bad JSON send-tab -> 400, zero namespace row created
  const badSendTab = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/send-tab`, {
      method: "POST",
      headers: { ...headers, "Content-Type": "application/json" },
      body: "[]",
    }),
    env,
  );
  assert.equal(badSendTab.status, 400);

  const countBefore = env.SYNC_DB.db
    .prepare("SELECT COUNT(*) AS cnt FROM namespaces WHERE namespace_id = ?")
    .get(ns).cnt;
  assert.equal(countBefore, 0);

  // Valid deltas hit MAX_NS_DELTAS / MAX_NS_BYTES
  assert.equal(
    (await worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/deltas`, {
        method: "POST",
        headers,
        body: new Uint8Array(64).fill(1),
      }),
      env,
    )).status,
    201,
  );
  assert.equal(
    (await worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/deltas`, {
        method: "POST",
        headers,
        body: new Uint8Array(64).fill(2),
      }),
      env,
    )).status,
    201,
  );
  const quotaExceeded = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas`, {
      method: "POST",
      headers,
      body: new Uint8Array(64).fill(3),
    }),
    env,
  );
  assert.equal(quotaExceeded.status, 429);

  // Per-IP /v2/ns/* rate limiting
  const envRate = makeEnv({ NS_RATE_PER_IP_LIMIT: "2" });
  const ipH = { Authorization: "Bearer tok-rate", "CF-Connecting-IP": "198.51.100.10" };
  assert.equal(
    (await worker.fetch(new Request(`https://sync.example/v2/ns/ns_rate_ip_01/deltas`, { method: "POST", headers: ipH, body: new Uint8Array(4) }), envRate)).status,
    201,
  );
  assert.equal(
    (await worker.fetch(new Request(`https://sync.example/v2/ns/ns_rate_ip_01/deltas`, { method: "POST", headers: ipH, body: new Uint8Array(4) }), envRate)).status,
    201,
  );
  assert.equal(
    (await worker.fetch(new Request(`https://sync.example/v2/ns/ns_rate_ip_01/deltas`, { method: "POST", headers: ipH, body: new Uint8Array(4) }), envRate)).status,
    429,
  );
});

test("SEC-34: checkpoint rejects malformed X-Compacted-Through-Seq, defaults safely, and pull reports missingSeqs", async () => {
  const env = makeEnv();
  const ns = "ns_gap_ckpt_01";
  const headers = { Authorization: "Bearer tok-gap" };

  // Push delta 1
  const d1 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas`, { method: "POST", headers, body: new Uint8Array([1, 2, 3]) }),
    env,
  );
  assert.equal(d1.status, 201);

  // Inject R2 failure on delta 2 -> returns 502 and records __MISSING__ gap tombstone
  const origPut = env.SYNC_BUCKET.put.bind(env.SYNC_BUCKET);
  env.SYNC_BUCKET.put = async () => { throw new Error("R2 transient failure"); };
  const d2 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas`, { method: "POST", headers, body: new Uint8Array([4, 5, 6]) }),
    env,
  );
  assert.equal(d2.status, 502);
  env.SYNC_BUCKET.put = origPut;

  // Push delta 3
  const d3 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas`, { method: "POST", headers, body: new Uint8Array([7, 8, 9]) }),
    env,
  );
  assert.equal(d3.status, 201);
  assert.equal((await d3.json()).seq, 3);

  // Pull reports deltas [1, 3] and missingSeqs [2], advancing nextSinceSeq to 3
  const pulled = await (
    await worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/deltas?since_seq=0`, { method: "GET", headers }),
      env,
    )
  ).json();
  assert.deepEqual(pulled.deltas.map((d) => d.seq), [1, 3]);
  assert.deepEqual(pulled.missingSeqs, [2]);
  assert.equal(pulled.nextSinceSeq, 3);

  // Malformed X-Compacted-Through-Seq -> 400
  const badHdr = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/checkpoint`, {
      method: "PUT",
      headers: { ...headers, "X-Compacted-Through-Seq": "abc" },
      body: new TextEncoder().encode("ckpt-v1"),
    }),
    env,
  );
  assert.equal(badHdr.status, 400);

  // Omitted header defaults to compacted_before_seq (0), never head_seq (3)
  const omittedHdr = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/checkpoint`, {
      method: "PUT",
      headers,
      body: new TextEncoder().encode("ckpt-v1"),
    }),
    env,
  );
  assert.equal(omittedHdr.status, 200);
  const ckBody = await omittedHdr.json();
  assert.equal(ckBody.compactedThroughSeq, 0);
  assert.equal(ckBody.prunedDeltas, 0);
});

test("SEC-40: non-string role never throws 500 and global PAIR_CREATE_RATE_LIMIT is enforced", async () => {
  const env = makeEnv({ PAIR_CREATE_RATE_LIMIT: "2", PAIR_CREATE_PER_IP_LIMIT: "10" });

  // Non-string senderRole/role handled cleanly without HTTP 500
  const created = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "Content-Type": "application/json", "CF-Connecting-IP": "192.0.2.1" },
      body: JSON.stringify({ senderRole: 12345, payloadB64: "AAAA" }),
    }),
    env,
  );
  assert.equal(created.status, 201);
  const { roomId, roomToken } = await created.json();

  const posted = await worker.fetch(
    new Request(`https://sync.example/v2/pair/${roomId}/msg`, {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Pairing-Token": roomToken },
      body: JSON.stringify({ role: { nested: true }, payloadB64: "BBBB" }),
    }),
    env,
  );
  assert.equal(posted.status, 201);

  // Distinct IP allowed up to global limit (2)
  const second = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "CF-Connecting-IP": "192.0.2.2" },
    }),
    env,
  );
  assert.equal(second.status, 201);

  // 3rd request from yet another IP hits global PAIR_CREATE_RATE_LIMIT (429)
  const third = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "CF-Connecting-IP": "192.0.2.3" },
    }),
    env,
  );
  assert.equal(third.status, 429);
});

test("W6 SEC-34/SEC-40: sentinel insert failure propagates and failed R2 deletes queue & sweep", async () => {
  // 1. Sentinel insert failure MUST propagate instead of silently advancing head_seq.
  let throwSentinel = true;
  const envSentinel = makeEnv({}, ({ op, query }) => {
    if (op === "run" && throwSentinel && query.includes("INSERT OR IGNORE INTO sync_deltas")) {
      throwSentinel = false;
      throw new Error("D1 sentinel insert failed");
    }
    return undefined;
  });
  const origPut = envSentinel.SYNC_BUCKET.put.bind(envSentinel.SYNC_BUCKET);
  envSentinel.SYNC_BUCKET.put = async () => {
    throw new Error("R2 put outage");
  };
  await assert.rejects(
    worker.fetch(
      new Request("https://sync.example/v2/ns/ns_sentinel_prop/deltas", {
        method: "POST",
        headers: { Authorization: "Bearer tok-sent" },
        body: new TextEncoder().encode("payload"),
      }),
      envSentinel,
    ),
    /D1 sentinel insert failed/,
  );
  envSentinel.SYNC_BUCKET.put = origPut;

  // 2. Pruned delta R2 objects during checkpoint compaction are deferred in pending_r2_deletes until grace elapses.
  const envRetry = makeEnv();
  const ns = "ns_r2_retry_01";
  const headers = { Authorization: "Bearer tok-retry" };
  const p1 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas`, {
      method: "POST",
      headers,
      body: new TextEncoder().encode("delta-1"),
    }),
    envRetry,
  );
  assert.equal(p1.status, 201);
  const deltaKey = envRetry.SYNC_BUCKET.putLog[0];

  const ck1 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/checkpoint`, {
      method: "PUT",
      headers: { ...headers, "X-Compacted-Through-Seq": "1" },
      body: new TextEncoder().encode("ckpt-1"),
    }),
    envRetry,
  );
  assert.equal(ck1.status, 200);
  assert.ok(envRetry.SYNC_BUCKET.objects.has(deltaKey), "pruned delta R2 object must survive grace window");
  const queued = envRetry.SYNC_DB.db
    .prepare("SELECT r2_key, failed_at_ms FROM pending_r2_deletes")
    .all();
  assert.deepEqual(
    queued.map((r) => r.r2_key),
    [deltaKey],
  );
  assert.ok(queued[0].failed_at_ms > Date.now() - 1000);

  // Pushing a delta before grace expires keeps deltaKey intact; once grace expires, next push sweeps it.
  await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas`, {
      method: "POST",
      headers,
      body: new TextEncoder().encode("delta-2"),
    }),
    envRetry,
  );
  assert.ok(envRetry.SYNC_BUCKET.objects.has(deltaKey));

  envRetry.SYNC_DB.db
    .prepare("UPDATE pending_r2_deletes SET failed_at_ms = ? WHERE r2_key = ?")
    .run(Date.now() - 1000, deltaKey);
  const p3 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas`, {
      method: "POST",
      headers,
      body: new TextEncoder().encode("delta-3"),
    }),
    envRetry,
  );
  assert.equal(p3.status, 201);
  const remaining = envRetry.SYNC_DB.db
    .prepare("SELECT r2_key FROM pending_r2_deletes")
    .all();
  assert.equal(remaining.length, 0);
  assert.ok(!envRetry.SYNC_BUCKET.objects.has(deltaKey));
});

test("W6 SEC-05: pair_rate_limits enforces hard row cap and evicts expired buckets", async () => {
  const env = makeEnv({ PAIR_CREATE_RATE_LIMIT: "10000", PAIR_CREATE_PER_IP_LIMIT: "10" });
  const nowMs = Date.now();
  const insertStmt = env.SYNC_DB.db.prepare(
    "INSERT INTO pair_rate_limits (ip_hash, window_start_ms, count) VALUES (?, ?, 1)",
  );
  for (let i = 0; i < 4096; i++) {
    insertStmt.run(`hash-${i}`, nowMs);
  }
  const capped = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "CF-Connecting-IP": "198.51.100.42" },
    }),
    env,
  );
  assert.equal(capped.status, 429);

  // Mark two rows expired (>1h old) -> evicted and global + per-IP buckets proceed.
  env.SYNC_DB.db
    .prepare("UPDATE pair_rate_limits SET window_start_ms = ? WHERE ip_hash IN ('hash-0', 'hash-1')")
    .run(nowMs - 2 * 60 * 60 * 1000);
  const allowed = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "CF-Connecting-IP": "198.51.100.42" },
    }),
    env,
  );
  assert.equal(allowed.status, 201);
});

test("S1.15: separated pair_rate_limits and ns_rate_limits prevent pairing IPv6 churn from blocking /v2/ns/* and prune by window", async () => {
  const env = makeEnv({
    PAIR_CREATE_RATE_WINDOW_SECS: "60",
    PAIR_CREATE_RATE_LIMIT: "10000",
    PAIR_CREATE_PER_IP_LIMIT: "10",
    NS_RATE_WINDOW_SECS: "60",
    NS_RATE_PER_IP_LIMIT: "10",
  });
  const nowMs = Date.now();
  const insertStmt = env.SYNC_DB.db.prepare(
    "INSERT INTO pair_rate_limits (ip_hash, window_start_ms, count) VALUES (?, ?, 1)",
  );
  for (let i = 0; i < 4096; i++) {
    insertStmt.run(`ipv6-hash-${i}`, nowMs);
  }

  // Pairing creation hits 429 because pair_rate_limits is saturated.
  const pairBlocked = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "CF-Connecting-IP": "2001:db8::1" },
    }),
    env,
  );
  assert.equal(pairBlocked.status, 429);

  // Authenticated /v2/ns/* traffic MUST still succeed using isolated ns_rate_limits.
  const nsOk = await worker.fetch(
    new Request("https://sync.example/v2/ns/ns_isolated_rl_01/deltas", {
      method: "POST",
      headers: { Authorization: "Bearer tok-iso", "CF-Connecting-IP": "2001:db8::1" },
      body: new Uint8Array([1, 2, 3]),
    }),
    env,
  );
  assert.equal(nsOk.status, 201);

  // Verify pair_rate_limits prunes after PAIR_CREATE_RATE_WINDOW_SECS (60s), NOT a 60-minute floor.
  env.SYNC_DB.db
    .prepare("UPDATE pair_rate_limits SET window_start_ms = ? WHERE ip_hash IN ('ipv6-hash-0', 'ipv6-hash-1')")
    .run(nowMs - 61_000);
  const pairRecovered = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "CF-Connecting-IP": "2001:db8::2" },
    }),
    env,
  );
  assert.equal(pairRecovered.status, 201);
});

test("S1.15: MISSING_R2_KEY_SENTINEL counts against MAX_NS_DELTAS quota and pull preserves hasMore when results.length > limit", async () => {
  const env = makeEnv({ MAX_NS_DELTAS: "4" });
  const ns = "ns_sentinel_quota_01";
  const headers = { Authorization: "Bearer tok-sq" };

  // Inject 3 failed R2 puts -> 3 sentinel rows in sync_deltas.
  const origPut = env.SYNC_BUCKET.put.bind(env.SYNC_BUCKET);
  env.SYNC_BUCKET.put = async () => {
    throw new Error("R2 unavailable");
  };
  for (let i = 0; i < 3; i++) {
    const r = await worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/deltas`, {
        method: "POST",
        headers,
        body: new Uint8Array([i + 1]),
      }),
      env,
    );
    assert.equal(r.status, 502);
  }
  env.SYNC_BUCKET.put = origPut;

  // 4th push (real delta) fills MAX_NS_DELTAS = 4.
  const d4 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas`, {
      method: "POST",
      headers,
      body: new Uint8Array([42]),
    }),
    env,
  );
  assert.equal(d4.status, 201);
  assert.equal((await d4.json()).seq, 4);

  // 5th push MUST be rejected with 429 because sentinels count against MAX_NS_DELTAS!
  const d5 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas`, {
      method: "POST",
      headers,
      body: new Uint8Array([99]),
    }),
    env,
  );
  assert.equal(d5.status, 429);

  // Pull with limit=2 across [1(sentinel), 2(sentinel), 3(sentinel), 4(real)]:
  // page 1 MUST report hasMore=true so the client pages cleanly to seq 4!
  const p1 = await (
    await worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/deltas?since_seq=0&limit=2`, {
        method: "GET",
        headers,
      }),
      env,
    )
  ).json();
  assert.equal(p1.hasMore, true);
  assert.deepEqual(p1.missingSeqs, [1, 2]);
  assert.equal(p1.deltas.length, 0);
  assert.equal(p1.nextSinceSeq, 2);

  const p2 = await (
    await worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/deltas?since_seq=${p1.nextSinceSeq}&limit=2`, {
        method: "GET",
        headers,
      }),
      env,
    )
  ).json();
  assert.equal(p2.hasMore, false);
  assert.deepEqual(p2.missingSeqs, [3]);
  assert.deepEqual(p2.deltas.map((d) => d.seq), [4]);
  assert.equal(p2.nextSinceSeq, 4);
});

test("S1.15: PUT /checkpoint delays deleting previous R2 object via pending_r2_deletes until grace period elapses", async () => {
  const env = makeEnv();
  const ns = "ns_delayed_ckpt_01";
  const headers = { Authorization: "Bearer tok-delay" };

  const put1 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/checkpoint`, {
      method: "PUT",
      headers,
      body: new TextEncoder().encode("ckpt-v1"),
    }),
    env,
  );
  assert.equal(put1.status, 200);
  const etag1 = put1.headers.get("ETag");
  const key1 = env.SYNC_BUCKET.putLog[0];

  const put2 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/checkpoint`, {
      method: "PUT",
      headers: { ...headers, "If-Match": etag1 },
      body: new TextEncoder().encode("ckpt-v2"),
    }),
    env,
  );
  assert.equal(put2.status, 200);
  const key2 = env.SYNC_BUCKET.putLog[1];

  // key1 MUST still exist in R2 immediately after PUT v2 and be queued with a future eligible timestamp.
  assert.ok(env.SYNC_BUCKET.objects.has(key1));
  assert.ok(env.SYNC_BUCKET.objects.has(key2));
  const pendingRow = env.SYNC_DB.db
    .prepare("SELECT r2_key, failed_at_ms FROM pending_r2_deletes WHERE r2_key = ?")
    .get(key1);
  assert.ok(pendingRow);
  assert.ok(pendingRow.failed_at_ms > Date.now() - 1000);

  // Triggering a delta push before grace window expires MUST keep key1 intact.
  await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas`, {
      method: "POST",
      headers,
      body: new Uint8Array([7]),
    }),
    env,
  );
  assert.ok(env.SYNC_BUCKET.objects.has(key1));

  // Once the grace period has elapsed, the next write sweeps key1 cleanly from R2 and D1.
  env.SYNC_DB.db
    .prepare("UPDATE pending_r2_deletes SET failed_at_ms = ? WHERE r2_key = ?")
    .run(Date.now() - 1000, key1);
  await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/deltas`, {
      method: "POST",
      headers,
      body: new Uint8Array([8]),
    }),
    env,
  );
  assert.ok(!env.SYNC_BUCKET.objects.has(key1));
  assert.ok(env.SYNC_BUCKET.objects.has(key2));
  assert.equal(
    env.SYNC_DB.db.prepare("SELECT COUNT(*) AS cnt FROM pending_r2_deletes").get().cnt,
    0,
  );
});

test("W1: pairing ops & namespace IP rate limits run before auth, CAS 412 includes ETag, compaction race rolls back R2, reserved names rejected", async () => {
  // 1. Windows reserved segment names rejected
  const resEnv = makeEnv();
  for (const badSeg of ["COM1", "LPT9", "CLOCK$", "CONIN$"]) {
    const r = await worker.fetch(
      new Request(`https://sync.example/v2/ns/${badSeg}/deltas`, {
        method: "GET",
        headers: { Authorization: "Bearer tok" },
      }),
      resEnv,
    );
    assert.equal(r.status, 400, `expected reserved segment ${badSeg} to be rejected`);
  }

  // 2. Pair ops IP rate limit runs BEFORE verifyRoomAndToken
  const pairEnv = makeEnv({ PAIR_OPS_PER_IP_LIMIT: "1", PAIR_CREATE_PER_IP_LIMIT: "10" });
  const ipHdr = { "CF-Connecting-IP": "198.51.100.55" };
  const firstGet = await worker.fetch(
    new Request("https://sync.example/v2/pair/nonexistent_room/msg", {
      method: "GET",
      headers: { ...ipHdr, "X-Pairing-Token": "tok" },
    }),
    pairEnv,
  );
  assert.equal(firstGet.status, 404);
  const secondGet = await worker.fetch(
    new Request("https://sync.example/v2/pair/nonexistent_room/msg", {
      method: "GET",
      headers: { ...ipHdr, "X-Pairing-Token": "tok" },
    }),
    pairEnv,
  );
  assert.equal(secondGet.status, 429);
  const throttledPost = await worker.fetch(
    new Request("https://sync.example/v2/pair/nonexistent_room/msg", {
      method: "POST",
      headers: { ...ipHdr, "X-Pairing-Token": "tok", "Content-Type": "application/json" },
      body: JSON.stringify({ payloadB64: "abc" }),
    }),
    pairEnv,
  );
  assert.equal(throttledPost.status, 429);
  const throttledDel = await worker.fetch(
    new Request("https://sync.example/v2/pair/nonexistent_room", {
      method: "DELETE",
      headers: { ...ipHdr, "X-Pairing-Token": "tok" },
    }),
    pairEnv,
  );
  assert.equal(throttledDel.status, 429);

  // 3. Namespace IP rate limit runs BEFORE preAuthorizeNamespace (even with missing/invalid bearer)
  const nsRateEnv = makeEnv({ NS_RATE_PER_IP_LIMIT: "1" });
  const nsIpHdr = { "CF-Connecting-IP": "203.0.113.42" };
  const r1 = await worker.fetch(
    new Request("https://sync.example/v2/ns/ns_ratelimit_test/deltas", {
      method: "GET",
      headers: nsIpHdr,
    }),
    nsRateEnv,
  );
  assert.equal(r1.status, 401);
  const r2 = await worker.fetch(
    new Request("https://sync.example/v2/ns/ns_ratelimit_test/deltas", {
      method: "GET",
      headers: nsIpHdr,
    }),
    nsRateEnv,
  );
  assert.equal(r2.status, 429);

  // 4. 412 CAS conflict returns ETag header + currentEtag body (pre-check and concurrent race)
  let injectConcurrentCas = false;
  let racedEtag = '"ckpt-raced-etag-123"';
  const casEnv = makeEnv({}, ({ op, query, db }) => {
    if (injectConcurrentCas && op === "run" && query.includes("SET checkpoint_etag = ?")) {
      injectConcurrentCas = false;
      db.prepare("UPDATE namespaces SET checkpoint_etag = ? WHERE namespace_id = ?").run(
        racedEtag,
        "ns_cas_412_test",
      );
    }
    return undefined;
  });
  const casHdr = { Authorization: "Bearer tok-cas" };
  const seed = await worker.fetch(
    new Request("https://sync.example/v2/ns/ns_cas_412_test/checkpoint", {
      method: "PUT",
      headers: casHdr,
      body: new TextEncoder().encode("ckpt-seed"),
    }),
    casEnv,
  );
  assert.equal(seed.status, 200);
  const seedEtag = seed.headers.get("ETag");

  const stale = await worker.fetch(
    new Request("https://sync.example/v2/ns/ns_cas_412_test/checkpoint", {
      method: "PUT",
      headers: { ...casHdr, "If-Match": '"wrong-etag"' },
      body: new TextEncoder().encode("ckpt-stale"),
    }),
    casEnv,
  );
  assert.equal(stale.status, 412);
  assert.equal(stale.headers.get("ETag"), seedEtag);
  assert.equal((await stale.json()).currentEtag, seedEtag);

  injectConcurrentCas = true;
  const raceResp = await worker.fetch(
    new Request("https://sync.example/v2/ns/ns_cas_412_test/checkpoint", {
      method: "PUT",
      headers: { ...casHdr, "If-Match": seedEtag },
      body: new TextEncoder().encode("ckpt-race"),
    }),
    casEnv,
  );
  assert.equal(raceResp.status, 412);
  assert.equal(raceResp.headers.get("ETag"), racedEtag);
  assert.equal((await raceResp.json()).currentEtag, racedEtag);

  // 5. Compaction racing past in-flight handlePushDelta rejects insert (409) and rolls back R2 object
  let injectCompaction = true;
  const compEnv = makeEnv({}, ({ op, query, db }) => {
    if (injectCompaction && op === "run" && query.includes("INSERT INTO sync_deltas")) {
      injectCompaction = false;
      db.prepare("UPDATE namespaces SET compacted_before_seq = 5 WHERE namespace_id = ?").run(
        "ns_comp_race_01",
      );
    }
    return undefined;
  });
  const compPush = await worker.fetch(
    new Request("https://sync.example/v2/ns/ns_comp_race_01/deltas", {
      method: "POST",
      headers: { Authorization: "Bearer tok-comp" },
      body: new TextEncoder().encode("raced-delta"),
    }),
    compEnv,
  );
  assert.equal(compPush.status, 409);
  const putKey = compEnv.SYNC_BUCKET.putLog[0];
  assert.ok(!compEnv.SYNC_BUCKET.objects.has(putKey), "raced R2 delta blob must be rolled back");
  assert.equal(
    compEnv.SYNC_DB.db
      .prepare("SELECT COUNT(*) AS cnt FROM sync_deltas WHERE namespace_id = ?")
      .get("ns_comp_race_01").cnt,
    0,
  );
});
