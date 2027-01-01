//! Which way a device is reached (area 11, "Both at once"; chunk MT14),
//! against the virtual devices in `examples/virtual_device.rs`: each is on
//! this machine's network, and those a test registers are on the network of
//! a radio too, which stands here for Jadpo's own ([`Air`]): it carries a
//! device's messages over a socket of its own, and counts them.
//!
//! jadpo-host-native's `radio.rs` has the same over OpenThread's simulated
//! radio.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv6Addr, SocketAddr, SocketAddrV6, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_lite::future::block_on;
use jadpo_matter::mesh::{Mesh, Registered};
use jadpo_matter::{
    Answered, Asking, Bluetooth, Config, Controller, Fabric, Happening, Removal, Tlv, TrustStore,
    Watch,
};

use crate::controller::{Device, TEST_VENDOR, controller_of, has_node, paired};
use crate::reports::next;

const LAMP: u64 = 0x61;
const PLUG: u64 = 0x62;
const ON_OFF: u32 = 0x0006;

/// Longer than anything takes on a machine busy with other tests, but for
/// what a test waits for on purpose.
const PATIENCE: Duration = Duration::from_secs(60);

/// How long a command has unless it says otherwise.
const USUAL: u64 = 5_000;

/// The port each device on the radio's network says it is at.
const PORT: u16 = 5540;

/// A radio's network.
struct Air {
    socket: UdpSocket,
    on: AtomicBool,
    /// Whether what its devices send is lost.
    deaf: AtomicBool,
    /// Whether what mDNS finds of its devices is only what Jadpo itself
    /// says there, as the network's border router.
    says: AtomicBool,
    registered: Mutex<Vec<Registered>>,
    /// Where on this machine each address on it is; one of no device's
    /// answers nothing.
    at: Mutex<BTreeMap<Ipv6Addr, SocketAddr>>,
    heard: async_channel::Receiver<(SocketAddrV6, Vec<u8>)>,
    /// How many messages it has taken to a device.
    carried: AtomicU32,
}

impl Air {
    fn new() -> Arc<Air> {
        let (say, heard) = async_channel::unbounded();
        let air = Arc::new(Air {
            socket: UdpSocket::bind(("127.0.0.1", 0)).expect("a socket"),
            on: AtomicBool::new(true),
            deaf: AtomicBool::new(false),
            says: AtomicBool::new(false),
            registered: Mutex::default(),
            at: Mutex::default(),
            heard,
            carried: AtomicU32::new(0),
        });
        let socket = air.socket.try_clone().expect("its other end");
        let end = Duration::from_millis(200);
        socket.set_read_timeout(Some(end)).expect("its timeout");
        let there = Arc::downgrade(&air);
        std::thread::spawn(move || {
            let mut data = [0; 2048];
            loop {
                let received = socket.recv_from(&mut data);
                let Some(air) = there.upgrade() else { return };
                let Ok((len, from)) = received else { continue };
                if !air.on.load(Ordering::SeqCst) || air.deaf.load(Ordering::SeqCst) {
                    continue;
                }
                let at = air.at.lock().unwrap();
                if let Some((address, _)) = at.iter().find(|(_, at)| **at == from) {
                    let from = SocketAddrV6::new(*address, PORT, 0, 0);
                    let _ = say.try_send((from, data[..len].to_vec()));
                }
            }
        });
        air
    }

    /// Registers `instance` at an address for each of `devices`, where that
    /// one is, or no one.
    fn register(&self, instance: &str, devices: &[Option<&Device>]) {
        let mut addresses = Vec::new();
        for (device, last) in devices.iter().zip(1..) {
            let address = Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, last);
            if let Some(device) = device {
                let port = u16::try_from(device.ready("port").as_u64().unwrap()).unwrap();
                let at = SocketAddr::from(([127, 0, 0, 1], port));
                self.at.lock().unwrap().insert(address, at);
            }
            addresses.push(address);
        }
        self.registered.lock().unwrap().push(Registered {
            instance: instance.to_string(),
            commissionable: false,
            port: PORT,
            addresses,
            text: Vec::new(),
        });
    }

    fn carried(&self) -> u32 {
        self.carried.load(Ordering::SeqCst)
    }

    fn turn(&self, on: bool) {
        self.on.store(on, Ordering::SeqCst);
    }
}

impl Mesh for Air {
    fn send(&self, to: SocketAddrV6, data: &[u8]) {
        assert_eq!(to.scope_id(), 0, "how the controller marks it stays there");
        if !self.on.load(Ordering::SeqCst) {
            return;
        }
        if let Some(at) = self.at.lock().unwrap().get(to.ip()) {
            self.carried.fetch_add(1, Ordering::SeqCst);
            let _ = self.socket.send_to(data, at);
        }
    }

    fn heard(&self) -> async_channel::Receiver<(SocketAddrV6, Vec<u8>)> {
        self.heard.clone()
    }

    fn is_on(&self) -> bool {
        self.on.load(Ordering::SeqCst)
    }

    fn carries(&self, address: &Ipv6Addr) -> bool {
        address.segments()[0] == 0xfd00
    }

    fn is_own(&self, _: IpAddr) -> bool {
        self.says.load(Ordering::SeqCst)
    }

    fn registered(&self) -> Vec<Registered> {
        if self.is_on() {
            self.registered.lock().unwrap().clone()
        } else {
            Vec::new()
        }
    }
}

fn fabric() -> Fabric {
    let (fabric, _root) =
        jadpo_matter::new_fabric(TEST_VENDOR, jadpo_matter::controller::now_unix()).unwrap();
    fabric
}

/// Plugs paired as `nodes`, by a controller that has stopped since, and the
/// names they are found under.
fn plugs<const N: usize>(fabric: &Fabric, nodes: [u64; N]) -> [(Device, String); N] {
    let mut first = controller_of(fabric.clone(), Bluetooth::System);
    let plugs = nodes.map(|node_id| {
        let plug = Device::start("plug", &["--max-interval", "60"]);
        paired(&first, &plug, node_id);
        let fabrics = plug.fabrics_until(has_node(node_id), Duration::from_secs(10));
        let instance = fabrics[0]["instance"].as_str().unwrap().to_string();
        (plug, instance)
    });
    first.stop();
    plugs
}

fn controller_with(fabric: Fabric, air: &Arc<Air>) -> Controller {
    Controller::start(Config {
        fabric,
        label: "Jadpo tests".to_string(),
        interface: None,
        test_devices: true,
        wifi: None,
        thread: None,
        bluetooth: Bluetooth::System,
        mesh: Some(Arc::clone(air) as Arc<dyn Mesh>),
        trust: TrustStore::built_in().unwrap(),
    })
    .expect("the controller starts")
}

/// The devices the controller says are on the radio's network, and whether
/// it says the radio reaches each.
fn placed(controller: &Controller) -> Vec<(u64, bool)> {
    let said = controller.handle().on_radio(PATIENCE);
    said.expect("it says").into_iter().collect()
}

/// Sends the switch's command `command`: 0 off, 1 on, 2 to the other.
fn switch(controller: &Controller, node_id: u64, command: u32) -> Answered {
    let asking = Asking::Invoke {
        endpoint: 1,
        cluster: ON_OFF,
        command,
        fields: Vec::new(),
    };
    block_on(controller.ask(i64::try_from(node_id).unwrap(), asking, USUAL))
}

fn is_on(controller: &Controller, node_id: u64) -> bool {
    let asking = Asking::Read {
        endpoint: 1,
        cluster: ON_OFF,
    };
    let node_id = i64::try_from(node_id).unwrap();
    match block_on(controller.ask(node_id, asking, 10_000)) {
        Answered::Attributes(attributes) => attributes.contains(&(0, Tlv::Bool(true))),
        other => panic!("expected its switch, got {other:?}"),
    }
}

/// Whether the lamp's switch is reported `on` within [`PATIENCE`].
fn hears(controller: &Controller, on: bool) {
    let until = Instant::now() + PATIENCE;
    while let Some(happened) = next(controller, until.saturating_duration_since(Instant::now())) {
        match happened {
            Happening::Reported { clusters, .. } => {
                let said = |one: &jadpo_matter::Reported| {
                    one.cluster == ON_OFF && one.attributes.contains(&(0, Tlv::Bool(on)))
                };
                if clusters.iter().any(said) {
                    return;
                }
            }
            other => panic!("expected a report, got {other:?}"),
        }
    }
    panic!("its switch was never reported {on}");
}

/// The chunk's own: one device over IP and another through the radio, which
/// is found over IP too and reached there while the radio is gone, its
/// subscription with it, and through the radio again once that has settled.
#[test]
fn a_device_found_both_ways_goes_by_the_radio_and_over_ip_while_that_is_gone() {
    let fabric = fabric();
    let [(mut lamp, name), (_plug, _)] = plugs(&fabric, [LAMP, PLUG]);
    let air = Air::new();
    air.register(&name, &[Some(&lamp)]);
    let controller = controller_with(fabric, &air);

    // With no session yet, by the way one would be opened, unasked.
    assert_eq!(placed(&controller), [(LAMP, true)]);
    assert_eq!(switch(&controller, PLUG, 1), Answered::Done);
    assert_eq!(air.carried(), 0, "it isn't on the radio's network");
    assert_eq!(switch(&controller, LAMP, 1), Answered::Done);
    assert!(air.carried() > 0, "it is on the radio's network");
    assert_eq!(block_on(controller.route(LAMP)), Some(true));
    assert_eq!(placed(&controller), [(LAMP, true)]);
    // At least a minute between its reports, so only its session closing
    // has it subscribed to again.
    assert!(controller.watch(Watch {
        node_id: LAMP,
        clusters: vec![ON_OFF],
        positions: Vec::new(),
        min_interval_ms: 0,
        max_interval_ms: 60_000,
    }));
    hears(&controller, true);

    // The radio goes: the next command needs nothing else.
    air.turn(false);
    assert_eq!(switch(&controller, LAMP, 0), Answered::Done);
    hears(&controller, false);
    lamp.tell("on", "on");
    hears(&controller, true);
    assert_eq!(switch(&controller, PLUG, 0), Answered::Done);
    assert_eq!(placed(&controller), []);

    // It returns, and has to last before anything goes back to it. While what
    // the device says through it is lost, only IP can bring an answer; what
    // the radio carries says less, since the session it had may still send.
    air.deaf.store(true, Ordering::SeqCst);
    air.turn(true);
    let returned = Instant::now();
    assert_eq!(
        switch(&controller, LAMP, 0),
        Answered::Done,
        "over IP still"
    );
    air.deaf.store(false, Ordering::SeqCst);
    hears(&controller, false);
    // Registered there, and said to be reached as it is.
    assert_eq!(placed(&controller), [(LAMP, false)]);
    // How long that is, `controller/ways.rs`'s own tests say, by a clock
    // they set. Here a session lost on a busy machine may end it sooner,
    // since the next one is opened by the radio.
    while placed(&controller) != [(LAMP, true)] {
        assert!(returned.elapsed() < 2 * PATIENCE, "it never went back");
        std::thread::sleep(Duration::from_millis(100));
    }
    // Its subscription goes back with it, whichever session it was on.
    std::thread::sleep(Duration::from_secs(2));
    let carried = air.carried();
    lamp.tell("on", "on");
    hears(&controller, true);
    assert_eq!(switch(&controller, LAMP, 0), Answered::Done);
    assert!(air.carried() > carried);
    assert_eq!(placed(&controller), [(LAMP, true)]);
    assert_eq!(block_on(controller.remove(LAMP)), Removal::Removed);
}

/// With no command to need it, a subscription moves by itself.
#[test]
fn a_subscription_moves_when_the_radio_goes() {
    let fabric = fabric();
    let [(mut lamp, name)] = plugs(&fabric, [LAMP]);
    let air = Air::new();
    air.register(&name, &[Some(&lamp)]);
    let controller = controller_with(fabric, &air);
    assert!(controller.watch(Watch {
        node_id: LAMP,
        clusters: vec![ON_OFF],
        positions: Vec::new(),
        min_interval_ms: 0,
        max_interval_ms: 60_000,
    }));
    hears(&controller, false);
    assert!(air.carried() > 0);
    air.turn(false);
    let gone = Instant::now();
    lamp.tell("on", "on");
    hears(&controller, true);
    assert!(gone.elapsed() < Duration::from_secs(45), "before it lapsed");
}

/// A command whose answer the radio lost has an outcome no one knows, so it
/// is never sent by the other way.
#[test]
fn a_command_whose_answer_was_lost_with_the_radio_is_not_sent_again() {
    let fabric = fabric();
    let [(lamp, name)] = plugs(&fabric, [LAMP]);
    let air = Air::new();
    air.register(&name, &[Some(&lamp)]);
    let controller = controller_with(fabric, &air);
    assert!(!is_on(&controller, LAMP));
    assert!(air.carried() > 0);

    air.deaf.store(true, Ordering::SeqCst);
    let asked = Instant::now();
    let answered = std::thread::scope(|scope| {
        let toggled = scope.spawn(|| switch(&controller, LAMP, 2));
        // Once the device has it, the radio goes for good.
        std::thread::sleep(Duration::from_secs(1));
        air.turn(false);
        toggled.join().unwrap()
    });
    assert_eq!(answered, Answered::Lost, "after {:?}", asked.elapsed());
    // Twice would have it off again.
    assert!(is_on(&controller, LAMP));
    // One sent by the way there is, is done, once.
    assert_eq!(switch(&controller, LAMP, 2), Answered::Done);
    assert!(!is_on(&controller, LAMP));
}

/// The radio is on its network and reaches the device no more, as one out
/// of its reach: the first command finds that out, and the next goes over
/// IP, as do those after it.
#[test]
fn a_device_the_radio_reaches_no_more_is_reached_over_ip() {
    let fabric = fabric();
    let [(lamp, name)] = plugs(&fabric, [LAMP]);
    let air = Air::new();
    air.register(&name, &[Some(&lamp)]);
    let controller = controller_with(fabric, &air);
    assert_eq!(switch(&controller, LAMP, 1), Answered::Done);
    assert!(air.carried() > 0);

    air.at.lock().unwrap().clear();
    assert_eq!(switch(&controller, LAMP, 0), Answered::Lost);
    assert!(is_on(&controller, LAMP), "it never had it");
    for command in [0, 1] {
        let asked = Instant::now();
        assert_eq!(switch(&controller, LAMP, command), Answered::Done);
        assert!(asked.elapsed() < Duration::from_secs(1), "it has a session");
    }
    assert_eq!(placed(&controller), [(LAMP, false)], "it is registered");
}

/// A border router says over mDNS where the devices on its Thread network are
/// (chunk MT18), and Jadpo hears itself: that is by the radio again, so it is
/// no second way, and nothing waits on it.
#[test]
fn what_jadpo_itself_says_of_a_device_is_no_other_way_to_it() {
    let fabric = fabric();
    let [(lamp, name)] = plugs(&fabric, [LAMP]);
    let air = Air::new();
    air.says.store(true, Ordering::SeqCst);
    air.register(&name, &[Some(&lamp)]);
    let controller = controller_with(fabric, &air);
    assert_eq!(switch(&controller, LAMP, 1), Answered::Done);
    assert!(air.carried() > 0);
    assert_eq!(placed(&controller), [(LAMP, true)]);

    // The radio reaches it no more, and neither does anything else.
    let at = std::mem::take(&mut *air.at.lock().unwrap());
    assert_eq!(switch(&controller, LAMP, 0), Answered::Lost);
    let gone = switch(&controller, LAMP, 0);
    assert!(!matches!(gone, Answered::Done), "{gone:?}");
    // It does again: by the radio, which nothing took it from.
    *air.at.lock().unwrap() = at;
    assert!(is_on(&controller, LAMP));
    assert_eq!(placed(&controller), [(LAMP, true)]);

    // Off its network, it leaves no way until another border router says
    // where the device is.
    air.turn(false);
    let gone = switch(&controller, LAMP, 0);
    assert!(!matches!(gone, Answered::Done), "{gone:?}");
    air.says.store(false, Ordering::SeqCst);
    let carried = air.carried();
    let start = Instant::now();
    while switch(&controller, LAMP, 0) != Answered::Done {
        assert!(start.elapsed() < PATIENCE, "it is never reached over IP");
    }
    assert!(!is_on(&controller, LAMP));
    assert_eq!(air.carried(), carried);
}

/// What registers under a device's name is only where to look. Another
/// device there, though it is the same fabric's, proves to be itself; and
/// nothing there at all costs the first command a little.
#[test]
fn a_stranger_under_a_devices_name_on_the_radios_network_only_costs_a_try() {
    let fabric = fabric();
    let [(_lamp, name), (plug, _)] = plugs(&fabric, [LAMP, PLUG]);
    for stranger in [Some(&plug), None] {
        let air = Air::new();
        air.register(&name, &[stranger]);
        let mut controller = controller_with(fabric.clone(), &air);
        assert_eq!(switch(&controller, LAMP, 1), Answered::Done);
        assert_eq!(air.carried() > 0, stranger.is_some(), "it was tried");
        assert!(is_on(&controller, LAMP));
        assert!(!is_on(&controller, PLUG), "the stranger did nothing");
        // It isn't tried again for each command.
        let carried = air.carried();
        assert_eq!(switch(&controller, LAMP, 0), Answered::Done);
        assert_eq!(placed(&controller), [(LAMP, false)]);
        assert_eq!(air.carried(), carried);
        controller.stop();
        let stopped = controller.handle().on_radio(PATIENCE);
        assert_eq!(stopped, None);
    }
}

/// Nor does a stranger that refuses at one of its addresses hide it at the
/// next.
#[test]
fn a_device_is_found_behind_a_stranger_at_one_of_its_addresses() {
    let fabric = fabric();
    let [(lamp, name), (plug, _)] = plugs(&fabric, [LAMP, PLUG]);
    let air = Air::new();
    air.register(&name, &[Some(&plug), Some(&lamp)]);
    // Only the radio leads to it: over IP it would be reached first where the
    // stranger takes longer to refuse than the radio's head start.
    air.says.store(true, Ordering::SeqCst);
    let controller = controller_with(fabric, &air);
    assert_eq!(switch(&controller, LAMP, 1), Answered::Done);
    let carried = air.carried();
    assert!(is_on(&controller, LAMP));
    assert!(air.carried() > carried, "through the radio");
    // The stranger isn't on the radio's network by its own name.
    air.says.store(false, Ordering::SeqCst);
    assert!(!is_on(&controller, PLUG));
}
