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
ARG NETBIRD_VERSION=0.85.0
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates libssl3 iputils-ping dnsutils curl iproute2 iptables \
    && curl -fsSL "https://pkgs.netbird.io/debian/pool/netbird_${NETBIRD_VERSION}_linux_amd64.deb" -o /tmp/netbird.deb \
    && dpkg-deb -x /tmp/netbird.deb /tmp/netbird \
    && install -m 0755 /tmp/netbird/usr/bin/netbird /usr/local/bin/netbird \
    && rm -rf /tmp/netbird /tmp/netbird.deb /var/lib/apt/lists/*
COPY --from=builder /build/target/release/pulse /usr/local/bin/pulse
COPY docker/login /usr/local/bin/login
RUN chmod +x /usr/local/bin/login \
    && mkdir -p /data /var/lib/netbird
ENV PULSE_HOST=0.0.0.0 \
    PULSE_PORT=3001 \
    PULSE_DATA_DIR=/data \
    PULSE_LOG=pulse_monitor=info,tower_http=warn,sqlx=warn
VOLUME ["/data", "/var/lib/netbird"]
EXPOSE 3001
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -fsS "http://127.0.0.1:${PULSE_PORT:-3001}/healthz" || exit 1
CMD ["pulse"]
