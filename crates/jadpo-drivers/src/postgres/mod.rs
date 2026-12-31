//! The PostgreSQL driver: [`Postgres`] implements the runtime's
//! [`Database`](jadpo_runtime::Database) with tokio-postgres over the
//! host's [`Transport`](crate::Transport), and [`classify`] reads its
//! errors into [`StoreError`](jadpo_runtime::StoreError).
//!
//! Hyperdrive pools by transaction (§2.6), and so may a pooler the driver
//! isn't told of, so it keeps session state only on a connection proved to be
//! the server's own, where a statement used again is prepared
//! ([`statements`]). Everywhere else every statement is unnamed
//! (`query_typed`). Each parameter's type is its
//! [`SqlValue`](jadpo_runtime::SqlValue)'s, and each transaction sets its
//! own isolation level in its `BEGIN`: read committed for an action that
//! loads no record, repeatable read for every other (area 6). Nor does
//! tokio-postgres name a statement of its own to look up a type
//! ([`extension_types`]).

mod classify;
#[cfg(feature = "postgres")]
mod driver;
#[cfg(feature = "postgres")]
mod extension_types;
#[cfg(feature = "postgres")]
mod share;
#[cfg(feature = "postgres")]
mod statements;
#[cfg(any(feature = "postgres", test))]
mod wire;

pub use classify::{Cause, classify};
#[cfg(feature = "postgres")]
pub use driver::{Listening, Postgres, Security};
#[cfg(feature = "postgres")]
pub use share::{MAX_OPEN, Share};
