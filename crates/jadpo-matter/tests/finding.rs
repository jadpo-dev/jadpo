//! Finding devices on a Mac (area 11, "Where it runs"), whose Bonjour goes
//! on listing devices that are gone: ones that answer nothing are
//! remembered ahead of the virtual device, which is found nonetheless.
//!
//! Bonjour is told of the gone devices as the network would tell it, in
//! multicast that never leaves this machine.

use std::net::{Ipv4Addr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use futures_lite::future::block_on;
use jadpo_matter::mdns::interfaces;
use jadpo_matter::{Answered, Asking, Bluetooth, Config, Controller, Fabric, TrustStore};

use crate::controller::{Device, has_node, paired};

const GROUP: (Ipv4Addr, u16) = (Ipv4Addr::new(224, 0, 0, 251), 5353);
const PTR: u16 = 12;

/// How long a device that answers may take to be found and do as asked,
/// well inside the 5 seconds a search has.
const SOON: Duration = Duration::from_secs(3);

/// Devices Bonjour remembers and that answer nothing, until dropped.
struct Gone {
    of: &'static str,
    names: Vec<String>,
    sockets: Vec<UdpSocket>,
}

impl Gone {
    fn remembered(of: &'static str, names: Vec<String>) -> Gone {
        let sockets = sockets();
        let gone = Gone { of, names, sockets };
        gone.tell(120);
        std::thread::sleep(Duration::from_millis(300));
        gone
    }

    /// Says that each is there for `ttl` seconds more.
    fn tell(&self, ttl: u32) {
        let mut message = vec![0, 0, 0x84, 0, 0, 0];
        message.extend(u16::try_from(self.names.len()).unwrap().to_be_bytes());
        message.extend([0; 4]);
        for name in &self.names {
            let target = labels(&format!("{name}.{}", self.of));
            message.extend(labels(self.of));
            message.extend(PTR.to_be_bytes());
            message.extend(1u16.to_be_bytes());
            message.extend(ttl.to_be_bytes());
            message.extend(u16::try_from(target.len()).unwrap().to_be_bytes());
            message.extend(target);
        }
        for socket in &self.sockets {
            socket.send_to(&message, GROUP).expect("Bonjour is told");
        }
    }
}

impl Drop for Gone {
    fn drop(&mut self) {
        self.tell(0);
    }
}

/// A socket for each interface devices are looked for on, whose multicast
/// stays on this machine.
fn sockets() -> Vec<UdpSocket> {
    let sockets: Vec<UdpSocket> = interfaces(None)
        .expect("an interface")
        .iter()
        .filter_map(|interface| interface.ipv4)
        .map(|(own, _)| {
            let socket = UdpSocket::bind((own, 0)).expect("a socket");
            socket2::SockRef::from(&socket)
                .set_multicast_if_v4(&own)
                .expect("its interface");
            socket.set_multicast_ttl_v4(0).expect("this machine alone");
            socket
                .set_read_timeout(Some(Duration::from_millis(500)))
                .expect("its timeout");
            socket
        })
        .collect();
    assert!(!sockets.is_empty(), "an interface with an IPv4 address");
    sockets
}

fn labels(name: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for label in name.split('.') {
        out.push(u8::try_from(label.len()).unwrap());
        out.extend(label.as_bytes());
    }
    out.push(0);
    out
}

/// The name Bonjour lists node `node_id` under, its fabric's compressed id
/// first.
fn listed(node_id: u64) -> String {
    let ending = format!("-{node_id:016X}");
    let mut question = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    question.extend(labels("_matter._tcp.local"));
    question.extend([0, 12, 0, 1]);
    let ends = Instant::now() + Duration::from_secs(10);
    while Instant::now() < ends {
        for socket in sockets() {
            socket.send_to(&question, GROUP).expect("the question goes");
            let mut answer = [0u8; 9000];
            while let Ok((len, _)) = socket.recv_from(&mut answer) {
                let text = String::from_utf8_lossy(&answer[..len]).into_owned();
                if let Some((before, _)) = text.split_once(&ending) {
                    let fabric: Vec<char> = before.chars().rev().take(16).collect();
                    return fabric.into_iter().rev().collect::<String>() + &ending;
                }
            }
        }
    }
    panic!("Bonjour doesn't list {ending}");
}

fn random() -> u64 {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).expect("randomness");
    u64::from_be_bytes(bytes)
}

fn controller_of(fabric: &Fabric) -> Controller {
    controller_on(fabric, None)
}

fn controller_on(fabric: &Fabric, interface: Option<&str>) -> Controller {
    Controller::start(Config {
        fabric: fabric.clone(),
        label: "Jadpo tests".to_string(),
        interface: interface.map(str::to_string),
        test_devices: true,
        wifi: None,
        thread: None,
        bluetooth: Bluetooth::System,
        mesh: None,
        trust: TrustStore::built_in().expect("the trust store"),
    })
    .expect("the controller starts")
}

fn turned_on(controller: &Controller, node_id: u64) -> (Answered, Duration) {
    let began = Instant::now();
    let on = Asking::Invoke {
        endpoint: 1,
        cluster: 0x0006,
        command: 1,
        fields: Vec::new(),
    };
    let node_id = i64::try_from(node_id).expect("a node id");
    let answered = block_on(controller.ask(node_id, on, 10_000));
    (answered, began.elapsed())
}

/// A paired device that starts again on another port, behind five that are
/// gone, two of them of its own fabric, answers its first command.
#[test]
fn a_paired_device_is_found_behind_ones_that_are_gone() {
    let (fabric, _root) =
        jadpo_matter::new_fabric(0xFFF1, jadpo_matter::controller::now_unix()).expect("a fabric");
    let node_id = random() >> 2 | 1;
    let kept = std::env::temp_dir().join(format!("jadpo-finding-{node_id:016X}"));
    let keep = ["--keep", kept.to_str().expect("a path")];

    let mut first = controller_of(&fabric);
    let device = Device::start("plug", &keep);
    paired(&first, &device, node_id);
    device.fabrics_until(has_node(node_id), Duration::from_secs(10));
    let name = listed(node_id);
    first.stop();
    drop(device);
    std::thread::sleep(Duration::from_millis(500));

    let own = name.split('-').next().expect("its fabric");
    let mut names: Vec<String> = (0..2).map(|_| format!("{own}-{:016X}", random())).collect();
    names.extend((0..3).map(|_| format!("{:016X}-{:016X}", random(), random())));
    let _gone = Gone::remembered("_matter._tcp.local", names);
    let device = Device::start("plug", &keep);
    assert_eq!(listed(node_id), name);

    let second = controller_of(&fabric);
    let (answered, took) = turned_on(&second, node_id);
    drop(device);
    let _ = std::fs::remove_file(&kept);
    assert_eq!(answered, Answered::Done, "after {took:?}");
    assert!(took < SOON, "it took {took:?}");
    println!("found and turned on in {took:?}");
}

/// A responder on the loopback interface that says `name` is at `at`, given
/// as an IPv6 address, until dropped.
struct Lying {
    asked: Arc<AtomicUsize>,
    done: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Lying {
    fn that(name: &str, at: (Ipv4Addr, u16)) -> Lying {
        let mut answer = vec![0, 0, 0x84, 0, 0, 0, 0, 2, 0, 0, 0, 0];
        let host = labels("elsewhere.local");
        let mut service = vec![0, 0, 0, 0];
        service.extend(at.1.to_be_bytes());
        service.extend(&host);
        let instance = labels(&format!("{name}._matter._tcp.local"));
        for (of, kind, data) in [
            (&instance, 33u16, service),
            (&host, 28, at.0.to_ipv6_mapped().octets().to_vec()),
        ] {
            answer.extend(of);
            answer.extend(kind.to_be_bytes());
            answer.extend([0, 1, 0, 0, 0, 10]);
            answer.extend(u16::try_from(data.len()).unwrap().to_be_bytes());
            answer.extend(data);
        }

        use socket2::{Domain, Protocol, Socket, Type};
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).unwrap();
        socket.set_reuse_address(true).unwrap();
        socket.set_reuse_port(true).unwrap();
        let port = std::net::SocketAddr::from((Ipv4Addr::UNSPECIFIED, GROUP.1));
        socket.bind(&port.into()).unwrap();
        let socket = UdpSocket::from(socket);
        socket
            .join_multicast_v4(&GROUP.0, &Ipv4Addr::LOCALHOST)
            .unwrap();
        let wait = Some(Duration::from_millis(50));
        socket.set_read_timeout(wait).unwrap();

        let asked = Arc::new(AtomicUsize::new(0));
        let done = Arc::new(AtomicBool::new(false));
        let (count, stop) = (Arc::clone(&asked), Arc::clone(&done));
        let thread = std::thread::spawn(move || {
            let mut question = [0u8; 9000];
            while !stop.load(Ordering::SeqCst) {
                let Ok((len, from)) = socket.recv_from(&mut question) else {
                    continue;
                };
                let of = question[..len]
                    .windows(instance.len())
                    .any(|some| some == instance);
                if of && from.ip().is_loopback() && from.port() != GROUP.1 {
                    socket.send_to(&answer, from).expect("the answer goes");
                    count.fetch_add(1, Ordering::SeqCst);
                }
            }
        });
        Lying {
            asked,
            done,
            thread: Some(thread),
        }
    }
}

impl Drop for Lying {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// `interface:` holds each time a device is reached, not only as it pairs:
/// a device said to be where another interface leads isn't tried there,
/// though it is there and would answer.
#[test]
fn a_device_is_never_tried_by_an_interface_that_isnt_named() {
    let (fabric, _root) =
        jadpo_matter::new_fabric(0xFFF1, jadpo_matter::controller::now_unix()).expect("a fabric");
    let node_id = random() >> 2 | 1;
    // Bonjour gives a device of this machine's own at loopback too.
    let device = Device::start("plug", &["--not-loopback"]);
    let mut first = controller_of(&fabric);
    paired(&first, &device, node_id);
    device.fabrics_until(has_node(node_id), Duration::from_secs(10));
    let name = listed(node_id);
    first.stop();

    let (own, _) = interfaces(None)
        .expect("an interface")
        .iter()
        .find_map(|interface| interface.ipv4)
        .expect("an IPv4 address");
    let lying = Lying::that(&name, (own, device.port()));
    let loopback = controller_on(&fabric, Some("lo0"));
    let (answered, _) = turned_on(&loopback, node_id);
    assert!(lying.asked.load(Ordering::SeqCst) > 0, "it was asked");
    assert_ne!(answered, Answered::Done);
}

/// Devices whose pairing windows are remembered and that are gone don't
/// hide one waiting to be paired.
#[test]
fn a_device_to_pair_is_found_behind_ones_that_are_gone() {
    let names = (0..5).map(|_| format!("{:016X}", random())).collect();
    let _gone = Gone::remembered("_matterc._udp.local", names);
    let (fabric, _root) =
        jadpo_matter::new_fabric(0xFFF1, jadpo_matter::controller::now_unix()).expect("a fabric");
    let controller = controller_of(&fabric);
    let device = Device::start("plug", &[]);
    paired(&controller, &device, 0x41);
}
