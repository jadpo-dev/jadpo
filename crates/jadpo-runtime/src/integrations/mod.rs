//! Calls that leave the process: providers, the one outside-call path,
//! signing, connection slots, outgoing and incoming webhooks, email, and
//! one query or action run from outside a route.

pub mod call;
pub mod email;
pub mod outgoing;
pub(crate) mod outside;
pub mod provider;
pub mod sigv4;
pub mod slots;
pub mod webhooks;
