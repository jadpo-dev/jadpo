//! The built-in Matter controller (area 11, "Matter devices"; chunk MT1
//! on): Jadpo's own types over rs-matter, pinned, so the protocol stack
//! can be replaced without the rest of Jadpo knowing.
//!
//! - [`fabric`]: a fabric's keys and certificates. [`fabric::new_fabric`]
//!   makes a root key and certificate, an intermediate key and
//!   certificate the root signs, Jadpo's own operational key and
//!   certificate the intermediate signs, and the fabric's group key;
//!   [`fabric::Fabric`] is what a `Matter.Fabric` setting holds, read
//!   back and checked whole before the app uses it. The root key is a
//!   [`fabric::RootKey`] of its own, written to a file only its owner
//!   reads and never into the setting.
//!
//! Every private key and the group key is held in memory that is wiped
//! when it is dropped, none of them is shown by `Debug`, and none appears
//! in an error.

pub mod fabric;

pub use fabric::{Fabric, FabricError, FabricSummary, RootKey, RootKeyError, new_fabric};
