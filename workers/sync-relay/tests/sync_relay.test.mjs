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
  assert.ok(!env.SYNC_BUCKET.objects.has(key2));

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
  const { roomId, pairingCode } = await createResp.json();

  for (let expectedSeq = 2; expectedSeq <= 16; expectedSeq++) {
    const r = await worker.fetch(
      new Request(`https://sync.example/v2/pair/${roomId}/msg`, {
        method: "POST",
        headers: { "Content-Type": "application/json", "X-Pairing-Code": pairingCode },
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
      headers: { "Content-Type": "application/json", "X-Pairing-Code": pairingCode },
      body: JSON.stringify({ payloadB64: "msg-17-overflow" }),
    }),
    env,
  );
  assert.equal(r17.status, 429);

  // Concurrent Promise.all posts (20 writers) -> strictly 16 succeed with unique seq 1..16, 4 get 429, zero 500s
  const concCreate = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "CF-Connecting-IP": "198.51.100.4" },
    }),
    env,
  );
  const { roomId: concRoomId, pairingCode: concCode } = await concCreate.json();
  const concResps = await Promise.all(
    Array.from({ length: 20 }, (_, i) =>
      worker.fetch(
        new Request(`https://sync.example/v2/pair/${concRoomId}/msg`, {
          method: "POST",
          headers: { "Content-Type": "application/json", "X-Pairing-Code": concCode },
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

  // 2. Simulate exact race: valid POST passes verifyRoomAndCode SELECT, then a 3rd wrong attempt locks room before INSERT runs!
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
  const { roomId: raceRoomId, pairingCode: raceCode } = await rc1.json();

  injectLockBeforeInsert = true;
  const racedPost = await worker.fetch(
    new Request(`https://sync.example/v2/pair/${raceRoomId}/msg`, {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Pairing-Code": raceCode },
      body: JSON.stringify({ payloadB64: "should-never-land-in-locked-room" }),
    }),
    raceEnv,
  );
  assert.equal(racedPost.status, 429);
  const msgCount = raceEnv.SYNC_DB.db
    .prepare("SELECT COUNT(*) AS cnt FROM pairing_messages WHERE room_id = ?")
    .get(raceRoomId);
  assert.equal(msgCount.cnt, 0, "no message may be written into a locked pairing room");

  // Also test GET race (room locked right after verifyRoomAndCode SELECT, even before DELETE runs)
  const rc2 = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "CF-Connecting-IP": "198.51.100.3", "Content-Type": "application/json" },
      body: JSON.stringify({ payloadB64: "secret-before-lock" }),
    }),
    raceEnv,
  );
  const { roomId: raceRoom2Id, pairingCode: raceCode2 } = await rc2.json();

  injectLockBeforeGet = true;
  const racedGet = await worker.fetch(
    new Request(`https://sync.example/v2/pair/${raceRoom2Id}/msg`, {
      method: "GET",
      headers: { "X-Pairing-Code": raceCode2 },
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

  // 2. Global D1 sliding-window creation rate limit across distinct IPs (PAIR_CREATE_RATE_LIMIT = 2)
  const envGlobalRate = makeEnv({
    MAX_ACTIVE_PAIR_ROOMS: "100",
    PAIR_CREATE_RATE_LIMIT: "2",
    PAIR_CREATE_PER_IP_LIMIT: "100",
  });
  assert.equal(
    (
      await worker.fetch(
        new Request("https://sync.example/v2/pair/create", {
          method: "POST",
          headers: { "CF-Connecting-IP": "198.51.100.11" },
        }),
        envGlobalRate,
      )
    ).status,
    201,
  );
  assert.equal(
    (
      await worker.fetch(
        new Request("https://sync.example/v2/pair/create", {
          method: "POST",
          headers: { "CF-Connecting-IP": "198.51.100.12" },
        }),
        envGlobalRate,
      )
    ).status,
    201,
  );
  const globalThrottled = await worker.fetch(
    new Request("https://sync.example/v2/pair/create", {
      method: "POST",
      headers: { "CF-Connecting-IP": "198.51.100.13" },
    }),
    envGlobalRate,
  );
  assert.equal(globalThrottled.status, 429);
  assert.ok(globalThrottled.headers.get("Retry-After"));

  // 3. Per-IP rate limit (PAIR_CREATE_PER_IP_LIMIT = 2)
  const envIpRate = makeEnv({
    MAX_ACTIVE_PAIR_ROOMS: "100",
    PAIR_CREATE_RATE_LIMIT: "100",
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

  // Verify concurrent Promise.all consumers never receive duplicate items
  for (const id of ["conc-1", "conc-2", "conc-3", "conc-4"]) {
    await worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/send-tab`, {
        method: "POST",
        headers,
        body: JSON.stringify({ id, encryptedPayloadB64: "conc" }),
      }),
      env,
    );
  }
  const [cr1, cr2, cr3] = await Promise.all([
    worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/send-tab?consume=true`, {
        method: "GET",
        headers: { Authorization: "Bearer sendtab-tok" },
      }),
      env,
    ),
    worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/send-tab?consume=true`, {
        method: "GET",
        headers: { Authorization: "Bearer sendtab-tok" },
      }),
      env,
    ),
    worker.fetch(
      new Request(`https://sync.example/v2/ns/${ns}/send-tab?consume=true`, {
        method: "GET",
        headers: { Authorization: "Bearer sendtab-tok" },
      }),
      env,
    ),
  ]);
  const allConsumedIds = [
    ...(await cr1.json()).items,
    ...(await cr2.json()).items,
    ...(await cr3.json()).items,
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
      body: JSON.stringify({ id: "fallback-tab-1", encryptedPayloadB64: "xyz" }),
    }),
    fallbackEnv,
  );
  const f1 = await worker.fetch(
    new Request(`https://sync.example/v2/ns/${ns}/send-tab?consume=true`, {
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
    new Request(`https://sync.example/v2/ns/${ns}/send-tab?consume=true`, {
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
