//! jadpo-matter's integration tests, one binary (docs/compiler-runtime.md
//! §2.7).

mod asking;
mod attestation;
mod bluetooth;
#[cfg(feature = "border-router")]
mod border_router;
mod controller;
mod dcl;
mod fabric;
#[cfg(target_os = "macos")]
mod finding;
mod hostile;
mod reports;
mod sharing;
mod ways;
