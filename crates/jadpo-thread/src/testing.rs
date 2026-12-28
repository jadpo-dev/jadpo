//! A Thread device for the tests (chunk MT13): OpenThread on a radio of its
//! own, registering a service as Thread devices do, by OpenThread's client,
//! and carrying the messages of a program on this machine, such as
//! jadpo-matter's virtual device, over Thread's own UDP.

use std::cell::Cell;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddrV6, UdpSocket as Local};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use async_io::{Async, Timer};
use futures_lite::future;
use getrandom::SysRng;
use openthread::spinel::{SpinelRadio, SpinelRadioResources};
use openthread::{
    OpenThread, OtResources, OtSrpResources, OtUdpResources, Radio as _, SrpConf, SrpService,
    SrpState, UdpSocket,
};
use rand_core::UnwrapErr;

use crate::kept::Kept;
use crate::link::{Broken, Guard, Line};
use crate::srp::UPDATE_MAX;

/// The port of a Matter device.
const PORT: u16 = 5540;

/// What a device registers of a service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    pub instance: String,
    /// Its type, such as `_matter._tcp`.
    pub kind: String,
    pub subtypes: Vec<String>,
    /// Its text record's keys and values.
    pub text: Vec<(String, String)>,
}

/// Runs a device with the radio at `device` on the network `dataset` holds,
/// carrying what the program at `port` of this machine says and is told,
/// until it fails: why. It forms the network where there is none, tells
/// `say` once it is on it, registers each of `services` as it comes, and tells
/// `say` once each is registered, and where.
pub fn run(
    device: &Path,
    dataset: &[u8],
    port: u16,
    services: &async_channel::Receiver<Service>,
    say: &impl Fn(String),
) -> String {
    async_io::block_on(async {
        match on(device, dataset, port, services, say).await {
            Ok(never) => match never {},
            Err(why) => why,
        }
    })
}

async fn on(
    device: &Path,
    dataset: &[u8],
    port: u16,
    services: &async_channel::Receiver<Service>,
    say: &impl Fn(String),
) -> Result<std::convert::Infallible, String> {
    use openthread::DeviceRole::{Child, Leader, Router};

    let said = |error| format!("{error:?}");
    let (line, _) = crate::probe::opened(device)
        .await
        .map_err(|refusal| refusal.to_string())?;
    let broken = Rc::new(Broken::default());
    let mut room: Box<SpinelRadioResources> = Box::default();
    let mut radio = SpinelRadio::new(Line::new(line, &broken), &mut room);
    let caps = radio.init().await.map_err(|_| "no answer".to_string())?;
    broken.started();
    let mut eui64 = [0; 8];
    getrandom::fill(&mut eui64).map_err(|error| error.to_string())?;
    let (mut random, mut kept) = (UnwrapErr(SysRng), Kept::default());
    let mut resources = Box::new(OtResources::new());
    let mut sockets: Box<OtUdpResources<1, UPDATE_MAX>> = Box::default();
    let mut registered: Box<OtSrpResources<4, 512>> = Box::new(OtSrpResources::new());
    let thread = OpenThread::new_with_udp_srp(
        eui64,
        &caps,
        &mut random,
        &mut kept,
        &mut resources,
        &mut sockets,
        &mut registered,
    )
    .map_err(said)?;
    thread.set_active_dataset_tlv(dataset).map_err(said)?;
    let host = format!("{:016X}", u64::from_be_bytes(eui64));
    thread
        .srp_set_conf(&SrpConf {
            host_name: &host,
            ..SrpConf::new()
        })
        .map_err(said)?;
    thread.srp_autostart().map_err(said)?;
    thread.enable_ipv6(true).map_err(said)?;
    thread.enable_thread(true).map_err(said)?;

    let every = SocketAddrV6::new(Ipv6Addr::UNSPECIFIED, PORT, 0, 0);
    let mesh = UdpSocket::bind(thread.clone(), &every).map_err(said)?;
    let local = Async::<Local>::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| e.to_string())?;
    let program = std::net::SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    // Whoever spoke last: the tests' devices have one controller.
    let peer: Cell<Option<SocketAddrV6>> = Cell::new(None);
    let inward = async {
        let mut room = vec![0; UPDATE_MAX];
        loop {
            let (length, _, from) = mesh.recv(&mut room).await.map_err(said)?;
            peer.set(Some(from));
            let heard = room.get(..length).unwrap_or_default();
            // The program may not listen yet, or any more.
            let _ = local.send_to(heard, program).await;
        }
    };
    let outward = async {
        let mut room = vec![0; UPDATE_MAX];
        loop {
            let Ok((length, _)) = local.recv_from(&mut room).await else {
                continue;
            };
            if let (Some(peer), Some(data)) = (peer.get(), room.get(..length)) {
                mesh.send(data, None, &peer).await.map_err(said)?;
            }
        }
    };
    let registering = async {
        while !matches!(thread.device_role(), Child | Router | Leader) {
            Timer::after(Duration::from_millis(100)).await;
        }
        say("attached".to_string());
        loop {
            let service = services.recv().await;
            let Ok(service) = service else {
                return future::pending().await;
            };
            let text = service.text.iter();
            let slot = thread
                .srp_add_service(&SrpService {
                    name: &service.kind,
                    instance_name: &service.instance,
                    subtype_labels: service.subtypes.iter().map(String::as_str),
                    txt_entries: text.map(|(key, value)| (key.as_str(), value.as_bytes())),
                    port: PORT,
                    priority: 0,
                    weight: 0,
                    lease_secs: 0,
                    key_lease_secs: 0,
                })
                .map_err(said)?;
            let mut done = false;
            while !done {
                Timer::after(Duration::from_millis(100)).await;
                thread
                    .srp_services(|one| {
                        done |= one.is_some_and(|(_, state, at)| {
                            at == slot && state == SrpState::Registered
                        });
                    })
                    .map_err(said)?;
            }
            let server = thread.srp_server_addr().map_err(said)?;
            say(format!("registered {} at {server:?}", service.instance));
        }
    };
    let failed = future::or(broken.wait(), async {
        thread.run(Guard::new(radio, &broken)).await
    });
    let failed = async { Err(failed.await) };
    future::or(failed, future::or(inward, future::or(outward, registering))).await
}
