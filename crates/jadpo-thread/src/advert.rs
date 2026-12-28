//! The registration server said in the network data, where devices look for
//! one (chunk MT13), as a service of Thread's own: this machine's address
//! and a port.
//!
//! The `openthread` crate has no safe call for a network's services, so
//! this file has the `unsafe` that takes: four calls of OpenThread's C
//! interface, each in [`OpenThread::with_instance`], which gives the
//! instance only while nothing else uses it. What must hold for them:
//!
//! - they run on the thread OpenThread runs on, which `thread` not being
//!   `Send` sees to;
//! - OpenThread keeps no pointer it is given: each points at a value on
//!   this stack, which it copies or fills before it returns;
//! - none of them calls back into this crate or `openthread`'s.
#![allow(unsafe_code)]

use std::net::Ipv6Addr;
use std::time::{Duration, Instant};

use openthread::OpenThread;
use openthread::sys::{
    OT_NETWORK_DATA_ITERATOR_INIT, otError, otError_OT_ERROR_NONE, otNetDataGetNextService,
    otServerAddService, otServerRegister, otServerRemoveService, otServiceConfig,
};

/// Whose services Thread's own are, and the two that say a registration
/// server: one's own address, and one that any of several answers to.
const THREAD: u32 = 44970;
const UNICAST: u8 = 0x5D;
const ANYCAST: u8 = 0x5C;

/// The most services read: more than fit in a network's 254 bytes.
const SERVICES: usize = 64;

/// The address and port of a server, as they are in the network data.
type Server = [u8; 18];

/// Whether this machine is said to be the network's registration server.
#[derive(Debug, Default)]
pub(crate) struct Advert {
    said: Option<Server>,
    /// When it will be, unless another is found first.
    due: Option<Instant>,
    /// Whether another was, when that was last looked at.
    is_anothers: bool,
}

impl Advert {
    /// Says that the server is at `address` and `port`, unless the network
    /// has another, as one shared with a hub does: its devices are then
    /// found through that one, by the hub too. Of two that start at once,
    /// both step back and wait another time. Called each time the network
    /// may have changed.
    pub(crate) fn keep(&mut self, thread: &OpenThread<'_>, address: Ipv6Addr, port: u16) {
        let server = server(address, port);
        self.is_anothers = another(thread, &address);
        if self.is_anothers {
            self.withdraw(thread);
            return;
        }
        if self.said == Some(server) {
            return;
        }
        let now = Instant::now();
        let due = *self.due.get_or_insert_with(|| now + wait());
        if now < due {
            return;
        }
        self.withdraw(thread);
        if add(thread, &server) {
            self.said = Some(server);
        }
    }

    /// Takes it back.
    pub(crate) fn withdraw(&mut self, thread: &OpenThread<'_>) {
        self.due = None;
        if self.said.take().is_some() {
            remove(thread);
        }
    }

    pub(crate) fn is_said(&self) -> bool {
        self.said.is_some()
    }

    /// Whether the network's devices register with another server.
    pub(crate) fn is_anothers(&self) -> bool {
        self.is_anothers
    }
}

/// A wait another machine's is unlikely to match: one to four seconds.
pub(crate) fn wait() -> Duration {
    let mut random = [0; 2];
    // Without randomness the longest will do.
    let part = match getrandom::fill(&mut random) {
        Ok(()) => u64::from(u16::from_le_bytes(random)) % 3000,
        Err(_) => 3000,
    };
    Duration::from_millis(1000 + part)
}

fn server(address: Ipv6Addr, port: u16) -> Server {
    let mut server = [0; 18];
    let (first, last) = server.split_at_mut(16);
    first.copy_from_slice(&address.octets());
    last.copy_from_slice(&port.to_be_bytes());
    server
}

/// Whether the network has a registration server that isn't at `own`.
fn another(thread: &OpenThread<'_>, own: &Ipv6Addr) -> bool {
    let mut iterator = OT_NETWORK_DATA_ITERATOR_INIT;
    for _ in 0..SERVICES {
        let mut service = otServiceConfig::default();
        let found = thread.with_instance(|instance| {
            // SAFETY: `instance` is live for this call, and both pointers
            // are to values of this function, written before it returns.
            unsafe { otNetDataGetNextService(instance, &raw mut iterator, &raw mut service) }
        });
        if !ok(found) {
            return false;
        }
        let data = service
            .mServiceData
            .get(..usize::from(service.mServiceDataLength))
            .unwrap_or_default();
        let at = &service.mServerConfig;
        let at = at
            .mServerData
            .get(..usize::from(at.mServerDataLength))
            .unwrap_or_default();
        if service.mEnterpriseNumber == THREAD && is_another(data, at, own) {
            return true;
        }
    }
    false
}

/// Whether a service of Thread's own is a registration server not at `own`.
fn is_another(service: &[u8], server: &[u8], own: &Ipv6Addr) -> bool {
    match service {
        [ANYCAST, ..] => true,
        [UNICAST] => server.len() >= 18 && !server.starts_with(&own.octets()),
        [UNICAST, address @ ..] => address.len() >= 18 && !address.starts_with(&own.octets()),
        _ => false,
    }
}

/// Adds the service to this machine's part of the network data, which
/// OpenThread then keeps the network's leader told of.
fn add(thread: &OpenThread<'_>, server: &Server) -> bool {
    let mut service = otServiceConfig {
        mEnterpriseNumber: THREAD,
        mServiceDataLength: 1,
        ..Default::default()
    };
    service.mServiceData = [0; 252];
    if let Some(first) = service.mServiceData.first_mut() {
        *first = UNICAST;
    }
    service.mServerConfig.set_mStable(true);
    service.mServerConfig.mServerDataLength = 18;
    if let Some(data) = service.mServerConfig.mServerData.first_chunk_mut() {
        *data = *server;
    }
    thread.with_instance(|instance| {
        // SAFETY: `instance` is live for these calls; the first copies
        // from `service`, whose two lengths are within its two arrays.
        unsafe {
            let added = otServerAddService(instance, &raw const service);
            ok(added) && ok(otServerRegister(instance))
        }
    })
}

fn remove(thread: &OpenThread<'_>) {
    let data = [UNICAST];
    thread.with_instance(|instance| {
        // SAFETY: `instance` is live for these calls; the first reads the
        // one byte of `data` it is told of.
        unsafe {
            otServerRemoveService(instance, THREAD, data.as_ptr(), 1);
            otServerRegister(instance);
        }
    });
}

fn ok(error: otError) -> bool {
    error == otError_OT_ERROR_NONE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_server_is_told_from_this_one_however_it_is_said() {
        let own: Ipv6Addr = "fd00::1".parse().unwrap();
        let (ours, other) = (server(own, 1), server("fd00::2".parse().unwrap(), 1));
        let whole = |server: &Server| [&[UNICAST][..], server].concat();
        for (service, at, expected) in [
            (vec![UNICAST], ours.to_vec(), false),
            // A later version says one byte more.
            (vec![UNICAST], [&ours[..], &[1]].concat(), false),
            (vec![UNICAST], other.to_vec(), true),
            (vec![UNICAST], Vec::new(), false),
            (whole(&ours), Vec::new(), false),
            (whole(&other), Vec::new(), true),
            (vec![ANYCAST, 1], Vec::new(), true),
            (vec![1], other.to_vec(), false),
            (Vec::new(), Vec::new(), false),
        ] {
            assert_eq!(is_another(&service, &at, &own), expected, "{service:?}");
        }
    }
}
