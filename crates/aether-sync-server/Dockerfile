# syntax=docker/dockerfile:1

# Build from the repository root:
#   docker build -f crates/aether-sync-server/Dockerfile -t aether-sync-server .
FROM rust:1.88-bookworm AS builder
WORKDIR /app

# Copy the real workspace manifest and lockfile alongside crates so `cargo build --locked`
# validates the exact repository dependency graph (only aether-core and aether-sync-server
# are compiled).
COPY Cargo.toml Cargo.lock ./
COPY crates crates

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
