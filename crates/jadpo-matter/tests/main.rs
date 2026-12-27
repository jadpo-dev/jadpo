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
mod hostile;
mod reports;
