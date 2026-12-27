//! The Matter connection's own Thread radio (area 11, "Through a radio of
//! Jadpo's own"; chunk MT12): `jadpo-thread` run beside the controller,
//! and what happens to it told to the worker holding the fabric. A host
//! built without the `radio` feature has `radio_absent.rs` in its place.

use std::net::{Ipv6Addr, SocketAddrV6};
use std::sync::Arc;

use jadpo_matter::mesh::Registered;
use jadpo_runtime::fabric::Radio as Happened;

use crate::matter::RadioSetting;

/// Whether this host has a radio's code.
pub(crate) const BUILT: bool = true;

/// The network of the connection's radio, as the controller reaches its
/// devices (chunk MT13): the same one whichever of the two starts again.
#[derive(Clone, Debug, Default)]
pub(crate) struct Mesh(jadpo_thread::Mesh);

impl Mesh {
    /// What the controller is given.
    pub(crate) fn shared(&self) -> Option<Arc<dyn jadpo_matter::Mesh>> {
        Some(Arc::new(self.clone()))
    }
}

impl jadpo_matter::Mesh for Mesh {
    fn send(&self, to: SocketAddrV6, data: &[u8]) {
        self.0.send(to, data);
    }

    fn heard(&self) -> async_channel::Receiver<(SocketAddrV6, Vec<u8>)> {
        self.0.heard()
    }

    fn is_on(&self) -> bool {
        self.0.is_on()
    }

    fn carries(&self, address: &Ipv6Addr) -> bool {
        self.0.carries(address)
    }

    fn registered(&self) -> Vec<Registered> {
        let registered = self.0.registered().into_iter();
        let as_found = |one: jadpo_thread::srp::Registered| Registered {
            instance: one.instance,
            commissionable: one.kind == jadpo_thread::srp::Kind::Commissionable,
            port: one.port,
            addresses: one.addresses,
            text: one.text,
        };
        registered.map(as_found).collect()
    }
}

/// What a controller is given to reach `mesh`'s devices, for the tests that
/// run one by itself.
#[doc(hidden)]
pub fn over(mesh: &jadpo_thread::Mesh) -> Arc<dyn jadpo_matter::Mesh> {
    Arc::new(Mesh(mesh.clone()))
}

/// A radio in use, on a thread of its own, until it is stopped.
pub(crate) struct Radio {
    running: jadpo_thread::Radio,
}

impl Radio {
    /// Starts using `setting`'s radio on the network `dataset` holds. A
    /// radio that can't be used stops nothing else, since devices on other
    /// networks are reached all the same: `told` is what happened to it.
    pub(crate) fn start(
        setting: &RadioSetting,
        dataset: &jadpo_matter::ThreadDataset,
        mesh: &Mesh,
        told: &async_channel::Sender<Happened>,
    ) -> Option<Radio> {
        let config = jadpo_thread::Config {
            device: setting.device.clone(),
            dataset: zeroize::Zeroizing::new(dataset.tlvs().to_vec()),
            mesh: mesh.0.clone(),
        };
        let variable = setting.variable.clone();
        let said = move |message: &str| format!("`{variable}`'s radio: {message}.");
        let tell = {
            let (told, said) = (told.clone(), said.clone());
            move |happened| {
                let happened = match happened {
                    jadpo_thread::Happened::Refused(refusal) => Happened::Refused {
                        message: said(&refusal.to_string()),
                    },
                    jadpo_thread::Happened::Joined { firmware, role } => Happened::Joined {
                        firmware,
                        role: role.name(),
                    },
                    jadpo_thread::Happened::Lost(why) => Happened::Lost {
                        message: said(&why),
                    },
                    jadpo_thread::Happened::Stopped(why) => Happened::Stopped {
                        message: said(&why),
                    },
                };
                // The newest matter most to whoever reads them late.
                let _ = told.force_send(happened);
            }
        };
        match jadpo_thread::Radio::start(config, tell) {
            Ok(running) => Some(Radio { running }),
            Err(error) => {
                let _ = told.force_send(Happened::Stopped {
                    message: said(&format!("its thread didn't start: {error}")),
                });
                None
            }
        }
    }

    /// Stops it, and waits until its device is let go.
    pub(crate) fn stop(self) {
        drop(self.running);
    }
}
