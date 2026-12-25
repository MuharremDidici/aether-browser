-- Aether Sync v2 Relay Schema (Cloudflare D1 / SQLite)
-- Zero-knowledge: server only stores opaque encrypted blobs, HMAC capability digests,
-- pairing room mailboxes, and Send-Tab continuity envelopes.

PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS pairing_rooms (
  room_id TEXT PRIMARY KEY,
  token_hmac TEXT NOT NULL, -- Existing DBs: recreate pairing_rooms (ephemeral 180s TTL)
  failed_attempts INTEGER NOT NULL DEFAULT 0,
  max_attempts INTEGER NOT NULL DEFAULT 3,
  created_at_ms INTEGER NOT NULL,
  expires_at_ms INTEGER NOT NULL,
  locked INTEGER NOT NULL DEFAULT 0
);

-- Rate limit table for /v2/pair/* routes ONLY (isolated from /v2/ns/* so IPv6 rotation on pairing
-- cannot saturate or rate-limit authenticated sync namespaces).
CREATE TABLE IF NOT EXISTS pair_rate_limits (
  ip_hash TEXT PRIMARY KEY,
  window_start_ms INTEGER NOT NULL,
  count INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_pair_rate_limits_window
  ON pair_rate_limits (window_start_ms);

-- Rate limit table for /v2/ns/* routes ONLY.
-- Existing DB migration: re-run this CREATE TABLE IF NOT EXISTS and CREATE INDEX IF NOT EXISTS.
CREATE TABLE IF NOT EXISTS ns_rate_limits (
  ip_hash TEXT PRIMARY KEY,
  window_start_ms INTEGER NOT NULL,
  count INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_ns_rate_limits_window
  ON ns_rate_limits (window_start_ms);

CREATE INDEX IF NOT EXISTS idx_pairing_rooms_expires
  ON pairing_rooms (expires_at_ms);

CREATE INDEX IF NOT EXISTS idx_pairing_rooms_created
  ON pairing_rooms (created_at_ms);

CREATE TABLE IF NOT EXISTS pairing_messages (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  room_id TEXT NOT NULL,
  seq INTEGER NOT NULL,
  sender_role TEXT NOT NULL,
  payload_b64 TEXT NOT NULL,
  created_at_ms INTEGER NOT NULL,
  UNIQUE (room_id, seq),
  FOREIGN KEY (room_id) REFERENCES pairing_rooms(room_id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_pairing_messages_room_seq
  ON pairing_messages (room_id, seq);

CREATE TABLE IF NOT EXISTS namespaces (
  namespace_id TEXT PRIMARY KEY,
  auth_hmac TEXT NOT NULL,
  head_seq INTEGER NOT NULL DEFAULT 0,
  next_delta_seq INTEGER NOT NULL DEFAULT 0, -- Existing DBs: ALTER TABLE namespaces ADD COLUMN next_delta_seq INTEGER NOT NULL DEFAULT 0;
  compacted_before_seq INTEGER NOT NULL DEFAULT 0,
  checkpoint_etag TEXT,
  checkpoint_r2_key TEXT, -- Existing DBs: ALTER TABLE namespaces ADD COLUMN checkpoint_r2_key TEXT;
  checkpoint_bytes INTEGER NOT NULL DEFAULT 0,
  checkpoint_updated_at_ms INTEGER,
  send_tab_head_seq INTEGER NOT NULL DEFAULT 0,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_namespaces_updated
  ON namespaces (updated_at_ms);

CREATE TABLE IF NOT EXISTS sync_deltas (
  namespace_id TEXT NOT NULL,
  seq INTEGER NOT NULL,
  r2_key TEXT NOT NULL,
  sha256_hex TEXT NOT NULL,
  byte_len INTEGER NOT NULL,
  created_at_ms INTEGER NOT NULL,
  PRIMARY KEY (namespace_id, seq),
  FOREIGN KEY (namespace_id) REFERENCES namespaces(namespace_id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_sync_deltas_ns_seq
  ON sync_deltas (namespace_id, seq);

CREATE TABLE IF NOT EXISTS send_tab_inbox (
  namespace_id TEXT NOT NULL,
  seq INTEGER NOT NULL,
  item_id TEXT NOT NULL,
  target_device_id TEXT,
  payload_json TEXT NOT NULL,
  created_at_ms INTEGER NOT NULL,
  PRIMARY KEY (namespace_id, seq),
  FOREIGN KEY (namespace_id) REFERENCES namespaces(namespace_id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_send_tab_ns_target_seq
  ON send_tab_inbox (namespace_id, target_device_id, seq);

CREATE TABLE IF NOT EXISTS pending_r2_deletes (
  r2_key TEXT PRIMARY KEY,
  failed_at_ms INTEGER NOT NULL,
  attempts INTEGER NOT NULL DEFAULT 1
);

CREATE INDEX IF NOT EXISTS idx_pending_r2_deletes_failed
  ON pending_r2_deletes (failed_at_ms);
