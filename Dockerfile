FROM node:22-slim AS web-builder

WORKDIR /app/web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web ./
RUN npm run build

FROM rust:1-slim-bookworm AS rust-builder

WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config && rm -rf /var/lib/apt/lists/*

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

RUN cargo build --release --bin archetype-server --bin archetype

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends git ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 1000 archetype \
    && useradd --uid 1000 --gid 1000 --create-home --shell /usr/sbin/nologin archetype \
    && mkdir -p /app /data \
    && chown -R archetype:archetype /app /data

WORKDIR /app
COPY --from=rust-builder /app/target/release/archetype-server /usr/local/bin/archetype-server
COPY --from=rust-builder /app/target/release/archetype /usr/local/bin/archetype
COPY --from=web-builder --chown=archetype:archetype /app/web/dist /app/web/dist

USER 1000:1000

ENV HOST=0.0.0.0 \
    PORT=8080 \
    DATA_DIR=/data \
    WEB_DIST_DIR=/app/web/dist

VOLUME ["/data"]
EXPOSE 8080

CMD ["archetype-server"]
