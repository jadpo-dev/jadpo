//! What a program is and how it starts: its compiled shape, its deployable,
//! its plan, the settings it started with, and serving it.

pub mod compiled;
pub mod config;
pub mod deployable;
pub mod flags;
pub mod operators;
pub(crate) mod plan;
pub(crate) mod race;
pub mod serve;
pub(crate) mod started;
