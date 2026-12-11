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

FROM ghcr.io/pelican-eggs/yolks:debian

USER root
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libssl3 iputils-ping dnsutils curl \
    && rm -rf /var/lib/apt/lists/*

# NetBird client is baked into the image. Extract the .deb instead of running
# the package post-install script (Pelican containers have no init service).
ARG NETBIRD_VERSION=0.85.0
RUN curl -fsSL "https://pkgs.netbird.io/debian/pool/netbird_${NETBIRD_VERSION}_linux_amd64.deb" -o /tmp/netbird.deb \
    && dpkg-deb -x /tmp/netbird.deb /tmp/netbird \
    && install -m 0755 /tmp/netbird/usr/bin/netbird /usr/local/bin/netbird \
    && rm -rf /tmp/netbird /tmp/netbird.deb

COPY --from=builder /build/target/release/pulse /usr/local/bin/pulse
COPY pelican/login /usr/local/bin/login
RUN chmod +x /usr/local/bin/login

ENV PULSE_HOST=0.0.0.0 \
    PULSE_DATA_DIR=/home/container/data \
    PULSE_LOG=pulse_monitor=info,tower_http=warn,sqlx=warn
EXPOSE 3001
CMD ["pulse"]
