# syntax=docker/dockerfile:1

FROM rust:1.88-bookworm AS builder
WORKDIR /app

COPY Cargo.lock ./
COPY crates/aether-core crates/aether-core
COPY crates/aether-sync-server crates/aether-sync-server

# Generate a minimal 2-member workspace Cargo.toml so building does not require the other 12 crates.
RUN cat > Cargo.toml <<'EOF'
[workspace]
resolver = "2"
members = [
  "crates/aether-core",
  "crates/aether-sync-server",
]

[workspace.package]
version = "4.6.1"
edition = "2021"
license = "MIT"

[workspace.dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = "1"
uuid = { version = "1", features = ["v4"] }
url = "2"
sysinfo = { version = "0.38", default-features = false, features = ["system"] }
dirs = "6"
rust-embed = { version = "8", features = ["compression"] }
mime_guess = { version = "2", default-features = false }
tao = "0.32"
http = "1"
sha2 = "0.10"
hmac = "0.12"
subtle = "2"
aes-gcm = { version = "0.10", features = ["zeroize"] }
scrypt = "0.11"
rand = "0.8"
base64 = "0.22"
zeroize = "1"
ureq = { version = "2", default-features = false }
proptest = "1"

[profile.release]
opt-level = "z"
lto = "fat"
panic = "abort"
strip = "symbols"
codegen-units = 1

[profile.release.package.aether-core]
opt-level = 3

[profile.release.package.scrypt]
opt-level = 3

[profile.release.package.aes-gcm]
opt-level = 3

[profile.release.package.serde_json]
opt-level = 3
EOF

# Build only the self-hosted sync server binary in release mode with `--locked`.
# NOTE: Cargo.lock at repo root contains all 14 workspace crates; if Docker builds fail because
# the pruned 2-member workspace differs from the full workspace Cargo.lock, supply the full
# workspace Cargo.toml or regenerate a dedicated sync-server lockfile in CI.
RUN cargo build --release --locked -p aether-sync-server --bin aether-sync-server

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --create-home --home-dir /data aether

COPY --from=builder /app/target/release/aether-sync-server /usr/local/bin/aether-sync-server

USER 10001:10001
WORKDIR /data
VOLUME ["/data"]

# SECURITY DEPLOYMENT REQUIREMENTS:
# 1. Terminate TLS in front of this container (e.g. Caddy, nginx, Cloudflare Tunnel, or Traefik).
#    Do NOT expose plaintext HTTP port 8787 directly to untrusted networks.
# 2. Set AETHER_SYNC_CAPABILITY_SECRET for closed/private deployments to require server-signed
#    per-namespace bearer capability tokens on all /v2/ns/* routes.
ENV AETHER_SYNC_ADDR=0.0.0.0:8787 \
    AETHER_SYNC_DATA_DIR=/data

EXPOSE 8787

HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
    CMD ["/usr/local/bin/aether-sync-server", "--healthcheck"]

ENTRYPOINT ["/usr/local/bin/aether-sync-server"]
