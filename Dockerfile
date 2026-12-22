FROM rust:1.100.1-slim AS chef
WORKDIR /build
RUN apt-get update \
    && apt-get install -y --no-install-recommends musl-tools ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && rustup target add x86_64-unknown-linux-musl \
    && cargo install cargo-chef --version 0.1.78 --locked

FROM chef AS planner
COPY Cargo.toml Cargo.lock ./
COPY server server
COPY validator validator
COPY scraper scraper
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /build/recipe.json recipe.json
# Cook only almanac-server's dependency graph and keep /usr/local/cargo/registry
# in the image layer so type=gha caching avoids re-downloading crates on hits.
RUN cargo chef cook --release --locked --package almanac-server --target x86_64-unknown-linux-musl --recipe-path recipe.json
COPY Cargo.toml Cargo.lock ./
COPY server server
COPY validator validator
COPY scraper scraper
RUN cargo build --release --locked --target x86_64-unknown-linux-musl -p almanac-server

FROM scratch
COPY --from=builder /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=builder /build/target/x86_64-unknown-linux-musl/release/server /server
COPY providers /data/providers
COPY models /data/models
COPY aliases.yaml /data/aliases.yaml
COPY schema /data/schema

ENV DATA_DIR=/data
ENV PORT=8080
ENV RUST_LOG=almanac_server=info,server=info,tower_http=info

USER 10001:10001
EXPOSE 8080

CMD ["/server"]
