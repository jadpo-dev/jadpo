//! Stores, reads and writes: the one store entry point, migrations, system
//! statements, caches and engines, files and their rows, and what lifecycle
//! and privacy do to stored records.

pub(crate) mod apart;
pub(crate) mod audit;
pub mod caches;
pub mod documents;
pub mod erasure;
pub mod export;
pub mod files;
pub(crate) mod migrate;
pub(crate) mod purge;
pub(crate) mod read;
pub mod redis;
pub mod rows;
pub mod sealed;
pub mod search;
pub mod statements;
pub(crate) mod store;
pub(crate) mod write;
