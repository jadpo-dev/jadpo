//! One binary for the crate's integration tests.

#[cfg(target_os = "linux")]
mod border;
mod flags;
#[cfg(target_os = "linux")]
mod forwarding;
mod line;
#[cfg(feature = "openthread")]
mod network;
mod passing;
mod publisher;
#[cfg(target_os = "linux")]
mod publishing;
mod refused;
mod registry;
#[cfg(target_os = "linux")]
mod routing;
#[cfg(feature = "openthread")]
mod simulated;
