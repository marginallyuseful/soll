# Red-CI backtest container — reproduces mined red-CI builds on Linux.
#
# The soundness-shadow red-CI probes only reproduce faithfully on Linux (on macOS
# the trpc suite fails at both base and head for OpenSSL/ALPN reasons, so no flip
# is observable). This image gives a Linux runtime with a Linux-built soll, so a
# dependency bump that breaks a test produces a real base->head flip.
#
# Build context = repo root. Build with BuildKit (cache mounts speed the soll build):
#   DOCKER_BUILDKIT=1 docker build -f scripts/shadow/docker/Dockerfile -t soll-redci .

# ── Stage 1: build soll for the container's Linux arch ───────────────────────
FROM rust:1-bookworm AS soll-build
WORKDIR /src
# Only what soll needs (keeps the layer small + cache-friendly).
COPY Cargo.toml Cargo.lock ./
COPY .cargo ./.cargo
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --bin soll && cp target/release/soll /soll

# ── Stage 2: Node + Bun runtime with the shadow harness ──────────────────────
FROM node:24-bookworm AS runtime
# git for checkouts; bun to run the TS harness; corepack ships with node for pnpm.
RUN apt-get update && apt-get install -y --no-install-recommends git ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && corepack enable
COPY --from=oven/bun:1 /usr/local/bin/bun /usr/local/bin/bun
COPY --from=soll-build /soll /usr/local/bin/soll

WORKDIR /soll-repo
# The shadow harness is pure Bun/Node builtins (no npm install needed).
COPY scripts ./scripts
COPY docs/validation/red-ci ./docs/validation/red-ci
COPY docs/validation/quarantine ./docs/validation/quarantine
COPY scripts/shadow/docker/entrypoint.sh /usr/local/bin/entrypoint.sh
RUN chmod +x /usr/local/bin/entrypoint.sh

ENV SOLL_BIN=/usr/local/bin/soll
# args: <shardIndex> <shardTotal>   env: REPO, CANDIDATES (optional override)
ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
