//! One binary for the crate's integration tests.

#[cfg(target_os = "linux")]
mod border;
mod flags;
mod line;
#[cfg(feature = "openthread")]
mod network;
mod publisher;
mod refused;
mod registry;
#[cfg(target_os = "linux")]
mod routing;
#[cfg(feature = "openthread")]
mod simulated;
