//! The integration tests of `jadpo-codegen`, one binary for the crate
//! (fewer binaries to link): each file beside this one is a module, and
//! `cargo test -p jadpo-codegen --test integration <module>::` runs one.

// The test helpers in crates/jadpo-syntax/tests/support, loaded once.
#[path = "../../jadpo-syntax/tests/support/call_cycles.rs"]
mod call_cycles;
#[path = "../../jadpo-syntax/tests/support/mutate.rs"]
mod mutate;
#[path = "../../jadpo-syntax/tests/support/project_edits.rs"]
mod project_edits;
#[path = "../../jadpo-syntax/tests/support/examples.rs"]
mod syntax_examples;

mod corpus;
mod deployable;
mod generate;
mod kept_project;
