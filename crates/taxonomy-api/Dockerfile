FROM rust:1-bookworm AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY crates/taxonomy-core/Cargo.toml crates/taxonomy-core/Cargo.toml
COPY crates/taxonomy-core/src crates/taxonomy-core/src
COPY crates/taxonomy-api/Cargo.toml crates/taxonomy-api/Cargo.toml
COPY crates/taxonomy-api/src crates/taxonomy-api/src
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=build /app/target/release/taxonomy-api /usr/local/bin/taxonomy-api
EXPOSE 8080
CMD ["taxonomy-api"]
