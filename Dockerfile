# syntax=docker/dockerfile:1.7
# Imagem do Mayas Control: um binário distroless com a SPA embutida.
# Meta da seção 8.1: imagem de até 40 MB.

FROM node:22-bookworm-slim AS web
WORKDIR /app/web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
COPY scripts/ /app/scripts/
RUN npm run build && npm run size

FROM rust:1-bookworm AS server
WORKDIR /app
ENV SQLX_OFFLINE=true
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY .sqlx ./.sqlx
COPY crates ./crates
COPY --from=web /app/web/build ./web/build
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target \
    cargo build --release --locked -p mayas-server \
    && cp target/release/mayas-server /mayas-server

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=server /mayas-server /usr/local/bin/mayas-server
ENV BIND_ADDR=0.0.0.0:8080 LOG_FORMAT=json
EXPOSE 8080
USER nonroot
ENTRYPOINT ["/usr/local/bin/mayas-server"]
