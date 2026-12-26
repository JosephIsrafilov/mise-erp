FROM rust:1-slim-bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends pkg-config libssl-dev ca-certificates && rm -rf /var/lib/apt/lists/*

WORKDIR /src
COPY Cargo.toml Cargo.lock* ./
COPY migrations ./migrations
COPY crates ./crates

ARG CARGO_BUILD_JOBS=2
RUN CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS} cargo build --release --workspace

FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --uid 10001 mise

WORKDIR /app
COPY --from=builder /src/target/release/mise-server /usr/local/bin/mise-server
COPY --from=builder /src/target/release/mise-admin /usr/local/bin/mise-admin
COPY migrations /app/migrations

USER mise
EXPOSE 8000

HEALTHCHECK --interval=10s --timeout=5s --retries=12 --start-period=15s \
  CMD curl -fsS http://127.0.0.1:8000/api/v1/health/ || exit 1

CMD ["mise-server"]
