FROM rust:1.97-slim-bookworm AS build
WORKDIR /src
COPY . .
ENV SQLX_OFFLINE=true
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --bins \
    && cp target/release/jobless-api target/release/jobless-worker /usr/local/bin/

FROM debian:bookworm-slim
RUN useradd --system --uid 10001 --no-create-home jobless
COPY --from=build /usr/local/bin/jobless-api /usr/local/bin/jobless-worker /usr/local/bin/
USER 10001
CMD ["jobless-api"]
