# The desk engine (gd-cored) as a container: it reads the channels' signals
# and runs over the native MT5 transport, and with CORE_FIND_ONLY=1 never
# trades. Built from transports/rust by deploy/desk/deploy_desk.sh.
FROM rust:1-bookworm AS build
# The workspace where the repo has it (as the hub's Dockerfile).
COPY . /work/transports/rust
WORKDIR /work/transports/rust
RUN cargo build --release -p gd-core --features mt5-native-transport --bin gd-cored

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates python3 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10002 --home /desk desk
COPY --from=build /work/transports/rust/target/release/gd-cored /usr/local/bin/gd-cored
COPY desk_health.py /usr/local/bin/desk_health.py
WORKDIR /desk
USER desk
EXPOSE 8791
CMD ["gd-cored"]
