//! The integration tests of `jadpo-host-native`, one binary for the crate:
//! each file beside this one is a module, and `cargo test -p
//! jadpo-host-native --test integration <module>::` runs one.

mod authority;
mod fetch;
mod kafka;
mod key_exchange;
#[cfg(all(unix, feature = "radio-testing"))]
#[path = "../../jadpo-thread/tests/line.rs"]
// Its radios that aren't OpenThread's are jadpo-thread's own tests'.
#[allow(dead_code)]
mod line;
mod mqtt;
#[cfg(all(unix, feature = "radio-testing"))]
mod radio;
mod redis_caches;
mod redis_entities;
mod redis_limits;
#[cfg(all(unix, feature = "radio-testing"))]
#[path = "../../jadpo-thread/tests/simulated.rs"]
mod simulated;
mod slow_clients;
mod smtp_tls;
mod websocket;
