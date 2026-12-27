//! One binary for the crate's integration tests.

mod line;
#[cfg(feature = "openthread")]
mod network;
mod refused;
#[cfg(feature = "openthread")]
mod simulated;
