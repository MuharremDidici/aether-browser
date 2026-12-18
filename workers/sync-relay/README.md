# Aether Sync v2 Relay (`workers/sync-relay`)

Zero-knowledge End-to-End Encrypted Sync v2 + 1-RTT SPAKE2 pairing relay for **Cloudflare Workers + R2 + D1** (`$0–$5/mo`).

## Architecture & Unit Economics

- **Zero-Knowledge:** All delta blobs (`AED2`), checkpoints, SPAKE2 messages, and Send-Tab envelopes are encrypted client-side before upload. The Worker only verifies HMAC-SHA256 capability digests (in constant time) and stores opaque ciphertext.
- **Free Tier Coverage (`$0/mo`):**
  - Workers Free: 100,000 requests/day
  - R2 Free: 10 GB storage, 1M Class A writes/mo, 10M Class B reads/mo, **`$0` egress**
  - D1 Free: 5 GB storage, 5M row reads/day, 100k row writes/day
- **Paid Workers Tier (`$5/mo` + usage):** Scales past 100,000 MAU for `~$9/mo` and 1,000,000 MAU for `~$88/mo` thanks to R2 zero egress and checkpoint compaction pruning old deltas.

## API Endpoints

- `GET /health` — Service liveness probe
- `POST /v2/pair/create` — Creates a 1-RTT SPAKE2 pairing room with a 6-character Crockford Base32 code (`180s` TTL, `3` max failed attempts)
- `POST /v2/pair/:room_id/msg` & `GET /v2/pair/:room_id/msg` — Exchanging opaque SPAKE2 messages (verifies `X-Pairing-Code` / `pairingCode` / `?code=` in constant time)
- `POST /v2/ns/:ns/deltas` & `GET /v2/ns/:ns/deltas?since_seq=N` — Append-only encrypted `AED2` delta push/pull with Bearer HMAC capability auth
- `PUT /v2/ns/:ns/checkpoint` & `GET /v2/ns/:ns/checkpoint` — `ETag` / `If-Match` CAS compacted checkpoint upload/fetch + automatic R2/D1 delta pruning
- `POST /v2/ns/:ns/send-tab` & `GET /v2/ns/:ns/send-tab` — Cross-device Send-Tab continuity inbox

## Deployment

```bash
cd workers/sync-relay
npm install

# 1. Provision D1 database & update database_id in wrangler.toml
npx wrangler d1 create aether-sync-db
npx wrangler d1 execute aether-sync-db --remote --file=./schema.sql

# 2. Provision R2 bucket (zero egress)
npx wrangler r2 bucket create aether-sync-v2

# 3. Configure HMAC pepper secret
npx wrangler secret put SYNC_HMAC_PEPPER

# 4. Deploy
npx wrangler deploy
```

For local development:

```bash
npx wrangler d1 execute aether-sync-db --local --file=./schema.sql
npx wrangler dev
```
