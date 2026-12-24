# syntax=docker/dockerfile:1.7
# The PostgreSQL CI's tests run against (docs/compiler-runtime.md §2.7):
# PostgreSQL 16 with pgvector, which stores and searches vectors (area 21),
# PostGIS, which stores geometries (area 20), and TimescaleDB, which keeps
# time-series entities in hypertables (area 5), each pinned. Chosen in
# chunk 5.5v1: the official image on Debian bookworm, pinned by digest, with
# pgvector and PostGIS from the PostgreSQL project's own packages at exact
# versions. `postgis/postgis:16-3.4` and its later tags are still built on
# Debian bullseye, whose support has ended, so nothing is installed on them.
#
# TimescaleDB (chunk TS1) comes from Timescale's own repository, which the
# PostgreSQL project's doesn't carry: its Apache-licensed build (`-oss-`),
# the only part Jadpo uses, with the repository's signing key pinned by
# digest. It must be preloaded, so the configuration every new cluster
# starts from names it, and its telemetry is off, since a test server
# reports nothing anywhere.
#
# An old pinned version leaves its repository's index after a few
# releases, and the build then fails naming it: bump it here.
FROM postgres:16.16-bookworm@sha256:cd0e9518bda5f2ea667ff84d22795d089720c883f288e215d97ce57437e8ef37

ARG PGVECTOR_VERSION=0.8.7-2.pgdg12+1
ARG POSTGIS_VERSION=3.7.0+dfsg-2.pgdg12+1
ARG TIMESCALEDB_VERSION=2.32.3~debian12-1616

ADD --checksum=sha256:eb53bd3dc31e06fbf1ed769139f12b1fffaf1958a96c9b4f9727c19aada83321 \
    https://packagecloud.io/timescale/timescaledb/gpgkey /usr/share/keyrings/timescaledb.asc

RUN set -eux; \
    chmod 644 /usr/share/keyrings/timescaledb.asc; \
    apt-get update; \
    apt-get install -y --no-install-recommends ca-certificates; \
    echo "deb [signed-by=/usr/share/keyrings/timescaledb.asc] https://packagecloud.io/timescale/timescaledb/debian/ bookworm main" \
        > /etc/apt/sources.list.d/timescaledb.list; \
    apt-get update; \
    apt-get install -y --no-install-recommends \
        "postgresql-16-pgvector=${PGVECTOR_VERSION}" \
        "postgresql-16-postgis-3=${POSTGIS_VERSION}" \
        "postgresql-16-postgis-3-scripts=${POSTGIS_VERSION}" \
        "timescaledb-2-loader-postgresql-16=${TIMESCALEDB_VERSION}" \
        "timescaledb-2-oss-postgresql-16=${TIMESCALEDB_VERSION}"; \
    rm -rf /var/lib/apt/lists/*; \
    printf "\nshared_preload_libraries = 'timescaledb'\ntimescaledb.telemetry_level = off\n" \
        >> /usr/share/postgresql/postgresql.conf.sample
