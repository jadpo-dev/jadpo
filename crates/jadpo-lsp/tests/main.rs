//! The integration tests of `jadpo-lsp`, one binary for the crate (fewer
//! binaries to link): each file beside this one is a module, and
//! `cargo test -p jadpo-lsp --test integration <module>::` runs one.

// The test helpers in crates/jadpo-syntax/tests/support, loaded once.
#[path = "../../jadpo-syntax/tests/support/call_cycles.rs"]
mod call_cycles;
#[path = "../../jadpo-syntax/tests/support/mutate.rs"]
mod mutate;
#[path = "../../jadpo-syntax/tests/support/project_edits.rs"]
mod project_edits;

mod completion;
mod declines;
mod fixes;
mod formatting;
mod hole_hover;
mod incremental;
mod make_setting;
mod query_sql;
mod quick_fixes;
mod records;
mod references;
mod rename;
mod route_hover;
mod serving;
mod support;
mod translations;
