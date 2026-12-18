# syntax=docker/dockerfile:1

FROM rust:1.85-bookworm AS builder
WORKDIR /app

COPY Cargo.toml Cargo.lock ./
COPY crates/aether-core crates/aether-core
COPY crates/aether-sync-server crates/aether-sync-server

# Build only the self-hosted sync server binary in release mode
RUN cargo build --release --manifest-path crates/aether-sync-server/Cargo.toml

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --create-home --home-dir /data aether

COPY --from=builder /app/target/release/aether-sync-server /usr/local/bin/aether-sync-server

USER 10001:10001
WORKDIR /data
VOLUME ["/data"]

ENV AETHER_SYNC_ADDR=0.0.0.0:8787 \
    AETHER_SYNC_DATA_DIR=/data

EXPOSE 8787

ENTRYPOINT ["/usr/local/bin/aether-sync-server"]
