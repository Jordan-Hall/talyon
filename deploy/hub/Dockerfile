# Talyon Hub + Web container image.
# Build from repository root:
#   docker build -f deploy/hub/Dockerfile -t talyon-hub .
FROM node:22-bookworm AS web
ENV LANG=en_GB.UTF-8 LC_ALL=en_GB.UTF-8 TZ=Europe/London
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-fund --no-audit
COPY web/ ./
COPY design/ /design/
RUN WEB_TEST_SLOW=1 npx tsc -b && npx vite build \
    && ! grep -qiE '<script>|<script [^>]*>[^<]' dist/index.html

FROM rust:1-bookworm AS build
WORKDIR /work
COPY Cargo.toml Cargo.lock ./
COPY crates/ ./crates/
COPY vendor/ ./vendor/
ARG CARGO_JOBS=2
ENV CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_BUILD_JOBS=${CARGO_JOBS}
RUN cargo build --release -p talyon-hub --no-default-features

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home /hub hub
COPY --from=build /work/target/release/talyon-hub /usr/local/bin/talyon-hub
COPY --from=web /web/dist /hub/web
WORKDIR /hub
USER hub
EXPOSE 8795
CMD ["bash", "-c", "set -a; [ -f /hub/secrets/surreal.env ] && . /hub/secrets/surreal.env; [ -f /hub/secrets/otel.env ] && . /hub/secrets/otel.env; set +a; CFG=/hub/talyon-hub.toml; [ -f \"$CFG\" ] || CFG=/hub/gd-hub.toml; exec talyon-hub serve --config \"$CFG\""]
