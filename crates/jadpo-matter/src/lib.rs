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
//! - [`attestation`]: whether a device is the certified product it claims
//!   to be (chunk MT2), its chain, revocation, its signature of a fresh
//!   challenge and its product's certification, against the
//!   [`trust_store::TrustStore`] each release carries; [`x509`] reads the
//!   certificates and revocation lists, and [`dcl`] makes the store
//!   from a reading of the CSA's ledger, as a release does.
//! - [`controller`]: the controller itself (chunk MT3), which finds
//!   devices over [`mdns`] and, out of the box, over Bluetooth, and gives
//!   those the network [`wifi`] (chunk MT8) or [`thread`] (chunk MT9)
//!   holds; [`mesh`] is how it reaches the devices on a Thread radio of
//!   Jadpo's own (chunk MT13).
//! - `border_router`: reading a Thread network's dataset from its border
//!   router (chunk MT10), built for `jadpo` alone.
//!
//! Every private key, the group key and a network's credentials are held in memory that is wiped
//! when it is dropped, none of them is shown by `Debug`, and none appears
//! in an error.

// A panic would take the server, and its hold on the fabric, down with
// it, so faults are values (docs/compiler-runtime.md §2.6); tests may
// still unwrap.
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

pub mod attestation;
mod bluetooth;
#[cfg(feature = "border-router")]
pub mod border_router;
pub mod controller;
pub mod dcl;
pub mod device;
pub mod fabric;
#[doc(hidden)]
pub mod fuzzing;
pub mod mdns;
pub mod mesh;
pub mod route;
pub mod thread;
pub mod tlv;
pub mod trust_store;
pub mod wifi;
pub mod x509;

pub use attestation::{Attestation, Attested, Evidence, Refusal, verify};
pub use bluetooth::Bluetooth;
pub use controller::{
    Answered, Asking, Code, Config, Controller, Discriminator, Handle, Happening, Happenings,
    OnRadio, PairRequest, Removal, Reported, ShareRequest, Shared, SharingCode, Step, WINDOW_SECS,
    Watch, positions,
};
pub use device::{Description, DeviceReport, EndpointReport, Network};
pub use fabric::{Fabric, FabricError, FabricSummary, RootKey, RootKeyError, new_fabric};
pub use mesh::Mesh;
pub use thread::{ThreadDataset, ThreadDatasetError};
pub use tlv::Tlv;
pub use trust_store::{Revocation, TrustStore};
pub use wifi::{Wifi, WifiError};
