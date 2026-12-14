FROM rust:bookworm AS builder
WORKDIR /app
COPY Cargo.toml Cargo.lock* ./
COPY crates crates
COPY src src
COPY static static
RUN cargo build --release --bin simulator-opcua-tps

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /data
COPY --from=builder /app/target/release/simulator-opcua-tps /usr/local/bin/simulator-opcua-tps
EXPOSE 6767 4840
ENTRYPOINT ["simulator-opcua-tps", "--data", "/data/simulator-opcua.json", "--http", "0.0.0.0:6767"]
