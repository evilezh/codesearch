# syntax=docker/dockerfile:1
FROM node:20-alpine AS ui-builder
WORKDIR /ui
COPY ui/package.json ui/pnpm-lock.yaml ./
RUN corepack enable && pnpm install --frozen-lockfile
COPY ui ./
RUN pnpm run build

FROM rust:1.78 AS builder
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY --from=ui-builder /ui/out ./ui/out
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y ca-certificates && rm -rf /var/lib/apt/lists/*
ENV HOME=/data
WORKDIR /app
COPY --from=builder /app/target/release/codesearch /usr/local/bin/codesearch
EXPOSE 3300
ENTRYPOINT ["codesearch"]
CMD ["mcp"]
