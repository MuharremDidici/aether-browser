# Aether Sync v2 Relay (`workers/sync-relay`)

Zero-knowledge End-to-End Encrypted Sync v2 + opaque pairing mailbox relay for **Cloudflare Workers + R2 + D1** (`$0–$5/mo`).

## Architecture & Unit Economics

- **Zero-Knowledge:** All delta blobs (`AED2`), checkpoints, pairing handshake envelopes (**ephemeral X25519 Diffie-Hellman** authenticated with a client-only 80-bit `pairing_secret` and domain-separated `HKDF-SHA256` + `AES-256-GCM` with `room_id || pkA || pkB` AAD — the relay never sees `pairing_secret` or plaintext `root_key_b64`), and Send-Tab envelopes are encrypted client-side before upload. The Worker verifies opaque CSPRNG `roomToken` digests and HMAC-SHA256 namespace capability tokens in constant time and stores only opaque ciphertext.
- **Free Tier Coverage (`$0/mo`):**
  - Workers Free: 100,000 requests/day
  - R2 Free: 10 GB storage, 1M Class A writes/mo, 10M Class B reads/mo, **`$0` egress**
  - D1 Free: 5 GB storage, 5M row reads/day, 100k row writes/day
- **Paid Workers Tier (`$5/mo` + usage):** Scales past 100,000 MAU for `~$9/mo` and 1,000,000 MAU for `~$88/mo` thanks to R2 zero egress and checkpoint compaction pruning old deltas.

## API Endpoints

All responses include `X-Content-Type-Options: nosniff`, enforce strict `4..=128`-character path segments, and return `405 Method Not Allowed` for unsupported HTTP methods.

- `GET /health` — Service liveness probe
- `POST /v2/pair/create` — Creates an opaque pairing mailbox room and returns only a CSPRNG `roomToken` (`180s` TTL, `3` max failed attempts, per-IP HMAC-hashed D1 `pair_rate_limits`). Never generates or accepts `pairingCode`.
- `POST /v2/pair/:room_id/msg` & `GET /v2/pair/:room_id/msg` — Exchanges opaque X25519 E2EE pairing envelopes (`joiner_hello`, `initiator_bundle`) authenticated strictly via `X-Pairing-Token`. Legacy `X-Pairing-Code` headers and `pairingCode` JSON fields are rejected (`400 Bad Request`).
- `DELETE /v2/pair/:room_id` — Consumes and deletes the pairing room and its `pairing_messages` rows immediately after key exchange (`X-Pairing-Token` auth).
- `POST /v2/ns/:ns/deltas` & `GET /v2/ns/:ns/deltas?since_seq=N&limit=M` — Append-only encrypted `AED2` delta push/pull with Bearer HMAC capability auth. Reserves `next_delta_seq` and commits R2 object + D1 `sync_deltas` row before publishing `head_seq`.
- `PUT /v2/ns/:ns/checkpoint` & `GET /v2/ns/:ns/checkpoint` — `ETag` / `If-Match` versioned R2-CAS compacted checkpoint upload/fetch + automatic R2/D1 delta pruning strictly capped by `MAX(seq)` in `sync_deltas` and client-supplied `X-Compacted-Through-Seq`.
- `POST /v2/ns/:ns/send-tab` & `GET /v2/ns/:ns/send-tab` — Cross-device Send-Tab continuity inbox. Broadcast rows (`target_device_id IS NULL`) are **preserved** when an individual device polls with `consume=true`, remaining visible to sibling devices; only device-targeted rows are consumed.

## Deployment

```bash
cd workers/sync-relay
npm install

# 1. Provision D1 database and REPLACE the placeholder database_id (00000000-...) in wrangler.toml
npx wrangler d1 create aether-sync-db
npx wrangler d1 execute aether-sync-db --remote --file=./schema.sql

# 2. Provision R2 bucket (zero egress)
npx wrangler r2 bucket create aether-sync-v2

# 3. Configure REQUIRED HMAC pepper secret (Worker fails closed with HTTP 500 if unset)
npx wrangler secret put SYNC_HMAC_PEPPER

# 4. Deploy
npx wrangler deploy
```

For local development (create `.dev.vars` with `SYNC_HMAC_PEPPER=<random-hex>` so requests do not fail closed with HTTP 500):

```bash
echo "SYNC_HMAC_PEPPER=$(openssl rand -hex 32)" > .dev.vars
npx wrangler d1 execute aether-sync-db --local --file=./schema.sql
npx wrangler dev
```

## Tests

```bash
node --test tests/sync_relay.test.mjs
```
