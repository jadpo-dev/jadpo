# syntax=docker/dockerfile:1.7
# A Thread border router to read a dataset from
# (tools/checks/border_router.py; area 11, "Through a border router on your
# network"): OpenThread's own daemon, its border agent and mDNS on, over
# its simulated radio, so there is no hardware. Built from OpenThread's
# release v2026.12.0, by its commit, with the Mbed TLS that commit pins,
# since no project publishes one built with these parts.
#
# Its POSIX host is built rather than its simulated node: that one's UDP
# stays inside its own simulated network, where nothing else reaches it.
FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c AS build

ARG OPENTHREAD_COMMIT=bc967cb5ef3f9a5cc880d2327b1c7a222768bb99

RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates cmake g++ git ninja-build

WORKDIR /openthread
RUN git init --quiet \
    && git fetch --quiet --depth 1 https://github.com/openthread/openthread "$OPENTHREAD_COMMIT" \
    && git checkout --quiet FETCH_HEAD \
    && git submodule --quiet update --init --recursive --depth 1 third_party/mbedtls/repo

# The daemon and its command line from the POSIX host, and the radio they
# drive from the simulation, with no other of OpenThread's programs.
RUN cmake -GNinja -B build/posix -DOT_PLATFORM=posix -DCMAKE_BUILD_TYPE=Release \
        -DOT_DAEMON=ON -DOT_LOG_OUTPUT=PLATFORM_DEFINED \
        -DOT_MTD=OFF -DOT_APP_NCP=OFF -DOT_PLATFORM_NETIF=ON -DOT_PLATFORM_UDP=ON \
        -DOT_BORDER_ROUTER=ON -DOT_BORDER_ROUTING=ON -DOT_MDNS=ON \
        -DOT_BORDER_AGENT=ON -DOT_BORDER_AGENT_ID=ON \
        -DOT_BORDER_AGENT_EPSKC=ON -DOT_BORDER_AGENT_MESHCOP_SERVICE=ON \
    && ninja -C build/posix ot-daemon ot-ctl
RUN cmake -GNinja -B build/simulation -DOT_PLATFORM=simulation -DCMAKE_BUILD_TYPE=Release \
        -DOT_FTD=OFF -DOT_MTD=OFF -DOT_APP_CLI=OFF -DOT_LINK_RAW=ON \
    && ninja -C build/simulation ot-rcp

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
RUN apt-get update \
    && apt-get install --yes --no-install-recommends libstdc++6 \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /openthread/build/posix/src/posix/ot-daemon /openthread/build/posix/src/posix/ot-ctl /usr/local/bin/
COPY --from=build /openthread/build/simulation/examples/apps/ncp/ot-rcp /usr/local/bin/
# `eth0` is the network its neighbours are on; `wpan0` its Thread network.
CMD ["ot-daemon", "--interface-name", "wpan0", "--backbone-interface-name", "eth0", "spinel+hdlc+forkpty:///usr/local/bin/ot-rcp?forkpty-arg=1"]
