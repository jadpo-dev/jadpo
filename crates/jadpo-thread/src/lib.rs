//! Jadpo's own Thread radio (area 11, "Through a radio of Jadpo's own";
//! chunk MT12): a USB dongle on OpenThread's radio co-processor firmware,
//! which sends and receives what OpenThread, in this process, gives it.
//!
//! - [`port`] is its serial device, [`hdlc`] how frames are put on that
//!   line, and [`spinel`] what is asked of it;
//! - [`probe`] opens a device and asks what it is, refusing one on other
//!   firmware with what was found;
//! - `stack`, with the feature `openthread`, runs OpenThread over it on a
//!   thread of its own: [`Radio::start`] forms or joins the network a
//!   dataset names, as a router.
//!
//! Jadpo's part has no `unsafe`: OpenThread's C++ is reached through the
//! `openthread` crate's safe interface alone.

// A panic would take the server's radio down with it, so faults are
// values (docs/compiler-runtime.md §2.6); tests may still unwrap.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::unreachable,
        clippy::unimplemented
    )
)]
// A radio is a Unix system's serial device: Linux's and macOS's.
#![cfg(unix)]

pub mod hdlc;
pub mod port;
pub mod probe;
pub mod spinel;

#[cfg(feature = "openthread")]
mod kept;
#[cfg(feature = "openthread")]
mod link;
#[cfg(feature = "openthread")]
mod stack;

pub use probe::Refusal;
#[cfg(feature = "openthread")]
pub use stack::{Config, Happened, Radio, Role};
