//! One binary for the crate's integration tests.

mod flags;
mod line;
#[cfg(feature = "openthread")]
mod network;
mod refused;
mod registry;
#[cfg(feature = "openthread")]
mod simulated;
