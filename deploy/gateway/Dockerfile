# The egress gateway's image (docs/language/11-integrations.md, "How a
# service reaches the hosts it is granted"; chunk K11c): `jadpo-gateway`,
# compiled here from crates/jadpo-gateway, which has no dependencies, with
# the official Rust image pinned by its digest, and nothing else. Built
# from that folder:
#
#   docker build --file deploy/gateway/Dockerfile crates/jadpo-gateway
#
# The image holds the one static binary and no shell. Jadpo starts it with
# every capability dropped, a read-only disk, no new privileges and
# forwarding off (crates/jadpo-host-native/src/services.rs), as the user
# below, which may listen on ports 53, 80 and 443 because Jadpo sets
# `net.ipv4.ip_unprivileged_port_start` to 0 inside its network namespace.
FROM rust:1.99-alpine@sha256:44819b27be4c97b0e4d7203bd2e02c4820f97700211b6a37fb4c246a2de59383 AS build

WORKDIR /src
COPY src ./src
# The Alpine toolchain targets musl, which links statically by default.
RUN rustc --edition 2024 --crate-type lib --crate-name jadpo_gateway \
        -C opt-level=3 -C codegen-units=1 src/lib.rs -o libjadpo_gateway.rlib \
    && rustc --edition 2024 --crate-name gateway \
        -C opt-level=3 -C codegen-units=1 -C strip=symbols \
        --extern jadpo_gateway=libjadpo_gateway.rlib src/main.rs -o jadpo-gateway

FROM scratch
COPY --from=build /src/jadpo-gateway /jadpo-gateway
USER 65534:65534
EXPOSE 53/udp 80 443
ENTRYPOINT ["/jadpo-gateway"]
