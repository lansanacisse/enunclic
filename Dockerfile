FROM rust:1.97-slim-bookworm AS build
WORKDIR /src
COPY . .
ENV SQLX_OFFLINE=true
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --bins \
    && cp target/release/jobless-api target/release/jobless-worker \
          target/release/fake-france-travail target/release/fake-mistral /usr/local/bin/

FROM debian:bookworm-slim AS base
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
RUN useradd --system --uid 10001 --no-create-home jobless
USER 10001

# Développement et tests seulement.
FROM base AS offres-fictives
COPY --from=build /usr/local/bin/fake-france-travail /usr/local/bin/
CMD ["fake-france-travail"]

FROM base AS modele-fictif
COPY --from=build /usr/local/bin/fake-mistral /usr/local/bin/
CMD ["fake-mistral"]

FROM base AS jobless
COPY --from=build /usr/local/bin/jobless-api /usr/local/bin/jobless-worker /usr/local/bin/
CMD ["jobless-api"]
