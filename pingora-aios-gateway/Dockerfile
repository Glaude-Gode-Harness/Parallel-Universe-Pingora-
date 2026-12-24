# Build from the repository root:
#   docker build -f pingora-aios-gateway/Dockerfile -t aios-pingora-gateway .
FROM rust:bookworm AS builder

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
       ca-certificates cmake clang libclang-dev make gcc g++ perl pkg-config \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src
COPY . .
RUN cargo build --release -p pingora-aios-gateway --features tls

FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /src/target/release/pingora-aios-gateway /usr/local/bin/aios-gateway

# The listen address is deliberately public inside the container network. The
# Cloudflare Worker/Container binding is the access boundary; the optional
# AIOS_GATEWAY_CLIENT_TOKEN adds a second check for callers.
ENV AIOS_GATEWAY_LISTEN=0.0.0.0:8080
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/aios-gateway"]
