//! The integration tests of `jadpo-host-native`, one binary for the crate:
//! each file beside this one is a module, and `cargo test -p
//! jadpo-host-native --test integration <module>::` runs one.

mod authority;
mod fetch;
mod kafka;
mod key_exchange;
mod mqtt;
mod redis_caches;
mod redis_entities;
mod redis_limits;
mod slow_clients;
mod smtp_tls;
mod websocket;
