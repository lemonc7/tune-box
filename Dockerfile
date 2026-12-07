FROM rust:1.100.0-slim-trixie AS builder

WORKDIR /app

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential \
        musl-tools \
    && rm -rf /var/lib/apt/lists/*

RUN rustup target add x86_64-unknown-linux-musl
RUN cargo install topcoat-cli --version 0.12.1 --locked

ENV CC_x86_64_unknown_linux_musl=musl-gcc
ENV CARGO_TARGET_X86_64_UNKNOWN_LINUX_LINKER=musl-gcc
ENV SQLX_OFFLINE=true

COPY . .
RUN cargo build \
    --locked \
    --release \
    --package tune-box \
    --target x86_64-unknown-linux-musl
RUN CARGO_NET_OFFLINE=true \
    CARGO_BUILD_TARGET=x86_64-unknown-linux-musl \
    topcoat asset bundle \
    --release \
    --package tune-box \
    --out /app/bundled-assets


FROM alpine:3.23 AS runtime

WORKDIR /app

ENV RUST_LOG=info,hyper_util=warn

RUN apk add --no-cache tzdata \
    && addgroup -g 1000 tune-box \
    && adduser -D -H -u 1000 -G tune-box tune-box \
    && mkdir -p /app/config /app/data /app/downloads \
    && chown -R tune-box:tune-box /app

COPY --from=builder --chown=tune-box:tune-box \
    /app/target/x86_64-unknown-linux-musl/release/tune-box \
    /app/server
COPY --from=builder --chown=tune-box:tune-box \
    /app/bundled-assets \
    /app/assets
USER tune-box
EXPOSE 8080
ENTRYPOINT ["/app/server"]
