# syntax=docker/dockerfile:1

FROM rust:1-bookworm AS builder
WORKDIR /build
RUN apt-get update \
    && apt-get install -y --no-install-recommends pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY migrations ./migrations
COPY templates ./templates
COPY static ./static
RUN cargo build --release --locked

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libssl3 iputils-ping dnsutils curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home-dir /data --shell /usr/sbin/nologin pulse \
    && mkdir -p /data \
    && chmod 700 /data \
    && chown pulse:pulse /data
COPY --from=builder /build/target/release/pulse /usr/local/bin/pulse
USER pulse
ENV PULSE_HOST=0.0.0.0 \
    PULSE_PORT=3001 \
    PULSE_DATA_DIR=/data \
    PULSE_LOG=pulse_monitor=info,tower_http=warn,sqlx=warn
VOLUME ["/data"]
EXPOSE 3001
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -fsS "http://127.0.0.1:${PULSE_PORT:-3001}/healthz" || exit 1
CMD ["pulse"]
