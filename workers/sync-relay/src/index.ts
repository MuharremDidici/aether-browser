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
 * - PUT  /v2/ns/:ns/checkpoint             (ETag If-Match CAS + delayed R2 retirement + delta pruning)
 * - GET  /v2/ns/:ns/checkpoint
 * - POST /v2/ns/:ns/send-tab               (Send-Tab continuity inbox)
 * - GET  /v2/ns/:ns/send-tab
 */

import {
  type Env,
  isValidRelaySegment,
  jsonResponse,
  ServerMisconfiguredError,
} from "./auth.ts";
import {
  handleGetCheckpoint,
  handlePullDeltas,
  handlePushDelta,
  handlePutCheckpoint,
} from "./namespaces.ts";
import {
  handlePairCreate,
  handlePairDelete,
  handlePairGetMsg,
  handlePairPostMsg,
} from "./pairing.ts";
import { handleGetSendTab, handlePostSendTab } from "./sendTab.ts";

export type { Env };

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
        if (!isValidRelaySegment(roomId)) {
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
        if (!isValidRelaySegment(roomId)) {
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
        if (!isValidRelaySegment(ns)) {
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
