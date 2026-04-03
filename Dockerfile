# Stage 1: Build
FROM rust:1.88-slim-bookworm AS builder
RUN apt-get update && apt-get install -y pkg-config libssl-dev cmake && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY . .
RUN cargo build --release

# Stage 2: Runtime
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y ca-certificates curl && rm -rf /var/lib/apt/lists/*
RUN useradd -m -u 1000 bastion
COPY --from=builder /app/target/release/bastion-server /usr/local/bin/bastion-server
COPY --from=builder /app/target/release/bastion-cli /usr/local/bin/bastion
COPY --from=builder /app/bastion.toml /data/bastion.toml
RUN mkdir -p /data && chown bastion:bastion /data
WORKDIR /data
USER bastion
EXPOSE 3000
HEALTHCHECK --interval=30s --timeout=3s CMD curl -f http://localhost:3000/api/v1/health || exit 1
ENV BASTION_DB_PATH=/data/bastion.db
ENV BASTION_HOST=0.0.0.0
CMD ["bastion-server"]
