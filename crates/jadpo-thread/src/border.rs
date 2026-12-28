//! Jadpo as its Thread network's border router (area 11, "Jadpo as a border
//! router"): a network interface of its own (chunk MT16), what is announced
//! of the network on the home's (chunk MT17), and what passes between the
//! two (chunk MT19).
//!
//! [`open`] checks what the machine must give for one, Linux, two of its
//! permissions and a TUN device, and names every one lacking with its fix.
//! The interface it brings up is closed: nothing is read from it or written
//! to it. It lasts as long as the [`Interface`]: the kernel removes it, with
//! whatever addresses it has, once its device is closed, as it is when the
//! process ends however it ends.
//!
//! [`BorderRouter::start`] then announces the network, once the radio's
//! thread says what it is ([`Side`]), on the home's:
//!
//! - [`nd`] reads and writes the messages, [`announce`] says which and
//!   when, and `links` which of the machine's networks is the home's;
//! - `run`, on Linux, is the thread with the sockets, and `netlink` asks
//!   the kernel for the addresses;
//! - what the network's devices register with Jadpo is found on the home's
//!   too (chunk MT18): [`mdns`] reads and writes those messages, [`publish`]
//!   says which and when, and `port` has the sockets;
//! - what passes between the two networks is decided by a [`gate`], which
//!   [`packet`] reads the packets for and [`nat64`] keeps the sessions with
//!   hosts that have no IPv6 for; `relay` has the sockets, on the home's
//!   side, and the radio's thread the other ([`Side`]);
//! - Jadpo's own interface holds one address of the Thread network's while
//!   it is announced, and the machine's route there, so that the kernel,
//!   which forwards nothing, drops its copy of what Jadpo passes on without
//!   telling the sender there is no way.

pub mod announce;
pub mod gate;
#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "only Linux has an interface to choose for")
)]
mod links;
pub mod mdns;
pub mod nat64;
pub mod nd;
#[cfg(target_os = "linux")]
mod netlink;
pub mod packet;
#[cfg(target_os = "linux")]
mod port;
pub mod publish;
#[cfg(target_os = "linux")]
mod relay;
#[cfg(target_os = "linux")]
mod run;
#[cfg(target_os = "linux")]
mod tun;

use std::sync::{Arc, Mutex, PoisonError};

use announce::Ranges;
use gate::{Passed, RANGES};
pub use links::Links;
use nat64::Mapped;
use nd::Prefix;
pub use publish::Count;

use crate::srp::Registered;
use jadpo_std::matter::{
    BORDER_ROUTER_CAPABILITIES as CAPABILITIES, BORDER_ROUTER_DEVICE as DEVICE,
};

/// What this machine, or how the server runs on it, lacks for a border
/// router. [`Missing::found`] and [`Missing::fix`] say so to a person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missing {
    /// The system isn't Linux.
    Linux,
    /// A permission of Linux's, by name.
    Capability(&'static str),
    /// There is no TUN device.
    Device,
    /// There is one, which the server may not open.
    DeviceRefused,
    /// The server may not ask the kernel over netlink, as under a systemd
    /// unit that restricts which sockets it opens.
    Netlink,
    /// Nor may it open the socket it hears by what is to be passed on.
    Packets,
    /// The kernel refuses the interface to a server that has the
    /// permission, as it does one in a container run by a user other than
    /// root on the host's network.
    Refused,
    /// IPv6 is off, in the kernel or for the network the server runs in,
    /// as it is in a container's own unless its engine is told otherwise.
    Ipv6,
    /// The interface couldn't be made, for the reason the system gave.
    Failed(String),
}

impl Missing {
    /// A word for it, for a program to read.
    pub fn word(&self) -> &'static str {
        match self {
            Missing::Linux => "border_router_unsupported",
            Missing::Capability(_) => "capability_missing",
            Missing::Device => "tun_missing",
            Missing::DeviceRefused => "tun_refused",
            Missing::Netlink => "netlink_refused",
            Missing::Packets => "packets_refused",
            Missing::Refused | Missing::Failed(_) => "interface_failed",
            Missing::Ipv6 => "ipv6_off",
        }
    }

    /// What was found.
    pub fn found(&self) -> String {
        match self {
            Missing::Linux => "a border router needs Linux, and this system isn't".to_string(),
            Missing::Capability(name) => {
                format!("the server runs without Linux's `{name}` permission")
            }
            Missing::Device => format!("this machine has no TUN device, `{DEVICE}`"),
            Missing::DeviceRefused => {
                format!("the server isn't allowed to open the TUN device, `{DEVICE}`")
            }
            Missing::Netlink => {
                "the server isn't allowed the netlink socket its network interface is set up through"
                    .to_string()
            }
            Missing::Packets => {
                "the server isn't allowed the packet socket it passes on what is sent to the Thread network through"
                    .to_string()
            }
            Missing::Refused => {
                "the system refused the server a network interface, though it has `CAP_NET_ADMIN`"
                    .to_string()
            }
            Missing::Ipv6 => "the server runs where IPv6 is off".to_string(),
            Missing::Failed(why) => format!("its network interface couldn't be made: {why}"),
        }
    }

    /// What to do about it, as an order.
    pub fn fix(&self) -> String {
        match self {
            Missing::Linux => "Run it on Linux, or remove `border_router: true`".to_string(),
            Missing::Capability(name) => {
                let short = name.trim_start_matches("CAP_");
                format!(
                    "Add `AmbientCapabilities={}` to its systemd unit, or start its container as root with `--cap-add {short}`",
                    CAPABILITIES.join(" ")
                )
            }
            Missing::Device => format!(
                "Load the kernel's module with `modprobe tun`, or start its container with `--device {DEVICE}`"
            ),
            Missing::DeviceRefused => format!(
                "Add `DeviceAllow={DEVICE} rw` to its systemd unit, or start its container with `--device {DEVICE}`"
            ),
            Missing::Netlink => {
                "Add `AF_NETLINK` to `RestrictAddressFamilies=` in its systemd unit".to_string()
            }
            Missing::Packets => {
                "Add `AF_PACKET` to `RestrictAddressFamilies=` in its systemd unit".to_string()
            }
            Missing::Refused => {
                "Run its container as root rather than rootless, on the host's network".to_string()
            }
            Missing::Ipv6 => {
                "Set `net.ipv6.conf.default.disable_ipv6=0` with `sysctl`, and take `ipv6.disable=1` off the kernel's command line if it is there, or start its container with `--network host`".to_string()
            }
            Missing::Failed(_) => {
                "Look for what confines the server, such as a seccomp or SELinux policy".to_string()
            }
        }
    }
}

impl std::fmt::Display for Missing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}. {}", self.found(), self.fix())
    }
}

impl std::error::Error for Missing {}

/// A network interface of Jadpo's own, up until it is dropped.
#[derive(Debug)]
pub struct Interface {
    name: String,
    index: u32,
    #[cfg(target_os = "linux")]
    _device: rustix::fd::OwnedFd,
}

impl Interface {
    /// Its name on this machine, `jadpo0` for the first.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its number, which stays its own if it is renamed.
    pub fn index(&self) -> u32 {
        self.index
    }
}

/// Has the programs this process starts get none of the permissions it was
/// given, which it keeps itself. Linux holds what is passed on for each
/// thread, and a thread has what the one that started it had: so a server
/// calls this first, before it has any other.
pub fn keep_permissions() -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    rustix::thread::clear_ambient_capability_set()?;
    Ok(())
}

/// Brings up an interface: `Err` everything it lacks.
#[cfg(target_os = "linux")]
pub fn open() -> Result<Interface, Vec<Missing>> {
    use rustix::fs::{Mode, OFlags};
    use rustix::io::Errno;
    use rustix::thread::CapabilitySet;

    let mut missing = Vec::new();
    // What can't be read isn't had.
    let held =
        rustix::thread::capabilities(None).map_or(CapabilitySet::empty(), |all| all.effective);
    let needed = [CapabilitySet::NET_ADMIN, CapabilitySet::NET_RAW];
    for (name, capability) in CAPABILITIES.into_iter().zip(needed) {
        if !held.contains(capability) {
            missing.push(Missing::Capability(name));
        }
    }
    // Closed in the programs the server starts, which would keep the
    // interface after it.
    let flags = OFlags::RDWR | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let device = match rustix::fs::open(DEVICE, flags, Mode::empty()) {
        Ok(device) => Some(device),
        Err(error) => {
            missing.push(match error {
                Errno::NOENT | Errno::NODEV | Errno::NXIO => Missing::Device,
                Errno::PERM | Errno::ACCESS => Missing::DeviceRefused,
                other => Missing::Failed(other.to_string()),
            });
            None
        }
    };
    let socket = match netlink::socket() {
        Ok(socket) => Some(socket),
        Err(error) => {
            missing.push(match error {
                Errno::AFNOSUPPORT | Errno::PERM | Errno::ACCESS => Missing::Netlink,
                other => Missing::Failed(other.to_string()),
            });
            None
        }
    };
    // Without the permission it is refused too, which was said.
    if held.contains(CapabilitySet::NET_RAW)
        && let Err(error) = relay::allowed()
    {
        missing.push(match error {
            Errno::AFNOSUPPORT | Errno::PERM | Errno::ACCESS => Missing::Packets,
            other => Missing::Failed(other.to_string()),
        });
    }
    let (Some(device), Some(socket), true) = (device, socket, missing.is_empty()) else {
        return Err(missing);
    };
    let made = tun::attach(&device).and_then(|name| {
        let index = netlink::bring_up(&socket, &name)?;
        // The kernel brings it up all the same, and refuses it every
        // address.
        let off = format!("/proc/sys/net/ipv6/conf/{name}/disable_ipv6");
        if std::fs::read_to_string(off).is_ok_and(|off| off.trim() != "0") {
            return Err(Errno::AFNOSUPPORT);
        }
        Ok((name, index))
    });
    match made {
        Ok((name, index)) => Ok(Interface {
            name,
            index,
            _device: device,
        }),
        Err(error) => Err(vec![match error {
            Errno::PERM => Missing::Refused,
            Errno::AFNOSUPPORT => Missing::Ipv6,
            other => Missing::Failed(other.to_string()),
        }]),
    }
}

/// Brings up an interface, which only Linux has.
#[cfg(not(target_os = "linux"))]
pub fn open() -> Result<Interface, Vec<Missing>> {
    Err(vec![Missing::Linux])
}

/// The Thread network, as the radio's thread tells its border router of it.
#[derive(Clone, Debug)]
pub struct Side(Arc<Shared>);

#[derive(Debug)]
struct Shared {
    /// The number of Jadpo's own interface on it.
    index: u32,
    known: Mutex<Known>,
    /// The Matter services registered with Jadpo.
    devices: Mutex<Arc<Vec<Registered>>>,
    /// The packets on their way to the Thread network, and from it.
    entering: Queue,
    leaving: Queue,
    /// What the Thread network is to be told is reached through Jadpo.
    beyond: Mutex<Beyond>,
    /// Whose range for hosts with no IPv6 it has.
    nat64: Mutex<Whose>,
    changed: (async_channel::Sender<()>, async_channel::Receiver<()>),
}

type Queue = (
    async_channel::Sender<Vec<u8>>,
    async_channel::Receiver<Vec<u8>>,
);

/// The most packets that wait for one of the two threads.
const WAITING: usize = 64;

/// What a Thread network's devices reach through Jadpo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Beyond {
    /// The ranges of the home's network.
    pub ranges: Vec<Prefix>,
    /// Where its hosts with no IPv6 are, if they are reached.
    pub nat64: Option<Mapped>,
}

/// Whose range for hosts with no IPv6 a Thread network has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Whose {
    #[default]
    Nobodys,
    Ours,
    Anothers,
}

/// What is known of the network.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Known {
    /// The radio is on none, or no longer.
    #[default]
    Lost,
    /// It is on one whose range is this, which another border router gives,
    /// and routes to.
    Anothers(Prefix),
    /// It is on one whose range Jadpo gives.
    Ours(Ranges),
}

impl Side {
    /// Of the border router whose own interface's number is `index`.
    pub fn new(index: u32) -> Side {
        Side(Arc::new(Shared {
            index,
            known: Mutex::default(),
            devices: Mutex::default(),
            entering: async_channel::bounded(WAITING),
            leaving: async_channel::bounded(WAITING),
            beyond: Mutex::default(),
            nat64: Mutex::default(),
            changed: async_channel::bounded(1),
        }))
    }

    /// The number of Jadpo's own interface on the network.
    pub fn index(&self) -> u32 {
        self.0.index
    }

    /// The network to announce, while the radio is on it.
    pub fn network(&self) -> Option<Ranges> {
        match self.known() {
            Known::Ours(network) => Some(network),
            Known::Anothers(_) | Known::Lost => None,
        }
    }

    /// The radio is on a network whose range is Jadpo's to announce.
    pub fn ours(&self, network: Ranges) {
        self.say(Known::Ours(network));
    }

    /// The radio is on a network whose range is `range`, which another
    /// border router gives.
    pub fn anothers(&self, range: Prefix) {
        self.say(Known::Anothers(range));
    }

    /// The Matter services of the network's devices that Jadpo is to have
    /// found on the home's: those `registered` with it, none while they
    /// register elsewhere.
    pub fn devices(&self, registered: Vec<Registered>) {
        let devices = self.0.devices.lock();
        let mut devices = devices.unwrap_or_else(PoisonError::into_inner);
        if **devices != registered {
            *devices = Arc::new(registered);
            let _ = self.0.changed.0.try_send(());
        }
    }

    /// The radio is on no network, for now at least.
    pub fn lost(&self) {
        self.say(Known::Lost);
    }

    fn say(&self, known: Known) {
        let mut now = self.0.known.lock().unwrap_or_else(PoisonError::into_inner);
        if *now != known {
            *now = known;
            // Full, it will be looked at as it is.
            let _ = self.0.changed.0.try_send(());
        }
    }

    fn known(&self) -> Known {
        *self.0.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Those services, as it was last told of them.
    pub fn registered(&self) -> Arc<Vec<Registered>> {
        let devices = self.0.devices.lock();
        Arc::clone(&devices.unwrap_or_else(PoisonError::into_inner))
    }

    /// A packet came from the Thread network that isn't for anyone there,
    /// lost if too many wait.
    pub fn leave(&self, packet: Vec<u8>) {
        if self.0.leaving.0.try_send(packet).is_ok() {
            let _ = self.0.changed.0.try_send(());
        }
    }

    /// The next of those.
    pub fn left(&self) -> Option<Vec<u8>> {
        self.0.leaving.1.try_recv().ok()
    }

    /// Passes a packet to the Thread network, unless too many wait.
    pub fn enter(&self, packet: Vec<u8>) -> bool {
        self.0.entering.0.try_send(packet).is_ok()
    }

    /// Waits for the next of those.
    pub async fn next_in(&self) -> Vec<u8> {
        match self.0.entering.1.recv().await {
            Ok(packet) => packet,
            // It has the other end itself, so it never closes.
            Err(_) => std::future::pending().await,
        }
    }

    /// What the network's devices reach through Jadpo now.
    pub fn beyond(&self) -> Beyond {
        let beyond = self.0.beyond.lock();
        beyond.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Has it be `beyond` from now on.
    pub fn reaches(&self, beyond: Beyond) {
        *self.0.beyond.lock().unwrap_or_else(PoisonError::into_inner) = beyond;
    }

    /// Whose range for hosts with no IPv6 the network has now.
    pub fn nat64(&self) -> Whose {
        *self.0.nat64.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Has it be `whose` from now on.
    pub fn has_nat64(&self, whose: Whose) {
        *self.0.nat64.lock().unwrap_or_else(PoisonError::into_inner) = whose;
    }
}

/// What a border router does on the home's network now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Doing {
    /// Nothing: the radio is on no network.
    #[default]
    Idle,
    /// Nothing: another border router gives the radio's network its range,
    /// and routes to it.
    Anothers,
    /// Looking for the home's network, or, once it is on one, asking the
    /// routers there what they are.
    Looking { interface: Option<String> },
    /// Announcing a route to the Thread network, and an address range for
    /// the home's where no router there gives it one.
    Announcing {
        interface: String,
        route: Prefix,
        range: Option<Prefix>,
    },
    /// Nothing, for a reason that needs something done.
    Waiting(Waiting),
}

/// Why there is nothing announced that should be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Waiting {
    /// No interface is up with IPv6 on.
    Down,
    /// The one `interface:` names isn't.
    Named(String),
    /// Several are, and nothing says which is the home's.
    Several(Vec<String>),
    /// Another program on this machine is a router of the home's network.
    Elsewhere { interface: String, route: Prefix },
    /// The system refused what it takes, for the reason it gave.
    Failed(String),
}

impl Waiting {
    /// What was found.
    pub fn found(&self) -> String {
        match self {
            Waiting::Down => {
                "no network interface of this machine is up with IPv6 on, so there is nowhere to announce the Thread network".to_string()
            }
            Waiting::Named(name) => {
                format!("`{name}`, which `interface:` names, isn't up with IPv6 on")
            }
            Waiting::Several(names) => format!(
                "this machine is on several networks ({}), and has no default route to say which is the home's",
                names.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")
            ),
            Waiting::Elsewhere { interface, .. } => format!(
                "another program on this machine makes it a router on `{interface}`, which what Jadpo announces would undo"
            ),
            Waiting::Failed(why) => {
                format!("the system refused what announcing the Thread network takes: {why}")
            }
        }
    }

    /// What to do about it, as an order.
    pub fn fix(&self) -> String {
        match self {
            Waiting::Down | Waiting::Named(_) => {
                "Check with `ip -6 address` that the interface is up and has an address that starts with `fe80`".to_string()
            }
            Waiting::Several(_) => {
                "Name the home's with `interface:` in the Matter connection".to_string()
            }
            Waiting::Elsewhere { route, .. } => {
                format!("Have that program announce a route to `{route}` too")
            }
            Waiting::Failed(_) => {
                "Look for what confines the server, such as a seccomp or SELinux policy".to_string()
            }
        }
    }
}

impl std::fmt::Display for Waiting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}. {}", self.found(), self.fix())
    }
}

/// Which of the Thread network's devices are found on the home's network.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Published {
    pub count: Count,
    /// Why none is, where something needs doing.
    pub refused: Option<Unpublished>,
}

/// Why no device is found on the home's network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unpublished {
    /// Another program has mDNS's port, and shares it with none.
    Taken,
    /// Another border router gives the Thread network its address range, and
    /// no router on the home's network leads there.
    Unrouted,
    /// The system refused what it takes, for the reason it gave.
    Failed(String),
}

impl Unpublished {
    /// What was found.
    pub fn found(&self) -> String {
        match self {
            Unpublished::Taken => {
                "another program on this machine keeps mDNS's port, UDP 5353, to itself, so nothing on the home's network finds the Thread network's devices".to_string()
            }
            Unpublished::Unrouted => {
                "another border router gives the Thread network its address range, and no router on the home's network says it leads to one, so the devices registered with Jadpo aren't found there".to_string()
            }
            Unpublished::Failed(why) => format!(
                "the system refused what it takes to have the Thread network's devices found on the home's: {why}"
            ),
        }
    }

    /// What to do about it, as an order.
    pub fn fix(&self) -> String {
        match self {
            Unpublished::Taken => {
                "Find it with `ss -ulpn 'sport = 5353'`, and stop it or have it share the port"
                    .to_string()
            }
            Unpublished::Unrouted => {
                "Look at whether that border router, such as a hub, is on the same network as this machine. With none that you know of, a device on the Thread network may be saying there is".to_string()
            }
            Unpublished::Failed(_) => {
                "Look for what confines the server, such as a seccomp or SELinux policy".to_string()
            }
        }
    }
}

/// What passes between the Thread network and the home's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Passage {
    /// Whether anything may.
    pub is_passing: bool,
    /// How much did since Jadpo started, and why the rest was refused.
    pub passed: Passed,
    /// Where devices reach the home's hosts that have no IPv6, if they do
    /// through Jadpo.
    pub nat64: Option<Mapped>,
    /// Whether they do through another border router.
    pub nat64_elsewhere: bool,
    /// Why no host with IPv6 is reached, where something needs doing.
    pub refused: Option<Unreached>,
}

/// Why no host on the home's network with IPv6 is reached, nor reaches a
/// device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unreached {
    /// This machine has no address on this interface that others there
    /// would write to, so there is no telling which are.
    Addressless(String),
    /// Routers give the network on this interface more address ranges than
    /// are passed between.
    Crowded(String),
}

impl Unreached {
    /// What was found.
    pub fn found(&self) -> String {
        match self {
            Unreached::Addressless(name) => format!(
                "this machine has no IPv6 address on `{name}` but its link-local one, so Jadpo can't tell which hosts are on the home's network, and passes nothing between them and the Thread network"
            ),
            Unreached::Crowded(name) => format!(
                "this machine has addresses in more than {RANGES} ranges on `{name}`, and Jadpo passes packets between the Thread network and the {RANGES} it had first, so a host with an address in the others alone doesn't reach it"
            ),
        }
    }

    /// What to do about it, as an order.
    pub fn fix(&self) -> String {
        match self {
            Unreached::Addressless(name) => format!(
                "Set `net.ipv6.conf.{name}.accept_ra=2` with `sysctl`, which has this machine take the address its router offers, or give it one in the network's range"
            ),
            Unreached::Crowded(name) => format!(
                "Look for the ranges nobody set up with `ip -6 address show dev {name}`, and for the router that gives them"
            ),
        }
    }
}

/// What the log is told of a border router, as it changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    Doing(Doing),
    Unpublished(Unpublished),
    Unreached(Unreached),
}

/// Jadpo as its Thread network's border router, on a thread of its own,
/// until it is stopped or dropped.
#[derive(Debug)]
pub struct BorderRouter {
    /// Its own interface's name.
    interface: String,
    side: Side,
    now: Arc<Mutex<Now>>,
    stop: async_channel::Sender<()>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

/// What a border router does now, as its thread keeps it and others read it.
#[derive(Debug, Default)]
struct Now {
    doing: Doing,
    published: Published,
    passage: Passage,
}

impl BorderRouter {
    /// Announces the network behind `interface`, once there is one, on the
    /// machine's own that `links` chooses, has its devices found there, and
    /// passes on what Matter takes between the two, telling `say` each time
    /// what it does changes, but at most every ten seconds.
    #[cfg(target_os = "linux")]
    pub fn start(
        interface: Interface,
        links: Links,
        say: impl Fn(Told) + Send + 'static,
    ) -> std::io::Result<BorderRouter> {
        let name = interface.name.clone();
        let side = Side::new(interface.index);
        let now = Arc::default();
        let (stop, stopped) = async_channel::bounded(1);
        let work = run::Work::new(interface, links, side.clone(), Arc::clone(&now))?;
        let thread = std::thread::Builder::new()
            .name("jadpo-border".to_string())
            .spawn(move || run::run(work, &stopped, &say))?;
        Ok(BorderRouter {
            interface: name,
            side,
            now,
            stop,
            thread: Mutex::new(Some(thread)),
        })
    }

    /// Announces nothing: only Linux has the [`Interface`] it takes.
    #[cfg(not(target_os = "linux"))]
    pub fn start(
        _interface: Interface,
        _links: Links,
        _say: impl Fn(Told) + Send + 'static,
    ) -> std::io::Result<BorderRouter> {
        Err(std::io::ErrorKind::Unsupported.into())
    }

    /// The name of Jadpo's own interface.
    pub fn interface(&self) -> &str {
        &self.interface
    }

    /// What the radio's thread tells it through.
    pub fn side(&self) -> Side {
        self.side.clone()
    }

    /// What it does now.
    pub fn doing(&self) -> Doing {
        let now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        now.doing.clone()
    }

    /// Which devices are found on the home's network now.
    pub fn published(&self) -> Published {
        let now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        now.published.clone()
    }

    /// What passes between the two networks now.
    pub fn passage(&self) -> Passage {
        let now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        now.passage.clone()
    }

    /// Takes back what it announced, and stops, its interface gone: a fifth
    /// of a second.
    pub fn stop(&self) {
        self.stop.close();
        let mut thread = self.thread.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(thread) = thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for BorderRouter {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each thing lacking is said in a sentence, and its fix as an order,
    /// the way a refused radio's are.
    #[test]
    fn everything_missing_names_its_fix() {
        let all = [
            Missing::Linux,
            Missing::Capability(CAPABILITIES[0]),
            Missing::Capability(CAPABILITIES[1]),
            Missing::Device,
            Missing::DeviceRefused,
            Missing::Netlink,
            Missing::Packets,
            Missing::Refused,
            Missing::Ipv6,
            Missing::Failed("Resource busy".to_string()),
        ];
        for missing in all {
            let (found, fix) = (missing.found(), missing.fix());
            assert!(found.starts_with(char::is_lowercase), "{found}");
            assert!(fix.starts_with(char::is_uppercase), "{fix}");
            for text in [&found, &fix] {
                assert!(!text.ends_with('.'), "{text}");
            }
            assert_eq!(missing.to_string(), format!("{found}. {fix}"));
        }
        assert_eq!(
            Missing::Capability("CAP_NET_RAW").to_string(),
            "the server runs without Linux's `CAP_NET_RAW` permission. Add `AmbientCapabilities=CAP_NET_ADMIN CAP_NET_RAW` to its systemd unit, or start its container as root with `--cap-add NET_RAW`"
        );
    }

    #[test]
    fn each_reason_for_waiting_names_its_fix() {
        let route = Ranges::of([1; 8]).route;
        let interface = "eth0".to_string();
        let names = vec!["eth0".to_string(), "wlan0".to_string()];
        for waiting in [
            Waiting::Down,
            Waiting::Named(interface.clone()),
            Waiting::Several(names),
            Waiting::Elsewhere { interface, route },
            Waiting::Failed("Resource busy".to_string()),
        ] {
            let (found, fix) = (waiting.found(), waiting.fix());
            assert!(!found.starts_with(char::is_uppercase), "{found}");
            assert!(fix.starts_with(char::is_uppercase), "{fix}");
            assert!(!found.ends_with('.') && !fix.ends_with('.'));
            assert_eq!(waiting.to_string(), format!("{found}. {fix}"));
        }
        let failed = Unpublished::Failed("Resource busy".to_string());
        for unpublished in [Unpublished::Taken, failed] {
            let (found, fix) = (unpublished.found(), unpublished.fix());
            assert!(found.starts_with(char::is_lowercase), "{found}");
            assert!(fix.starts_with(char::is_uppercase), "{fix}");
            assert!(!found.ends_with('.') && !fix.ends_with('.'));
        }
        let unreached = Unreached::Addressless("eth0".to_string());
        let (found, fix) = (unreached.found(), unreached.fix());
        assert!(found.starts_with(char::is_lowercase), "{found}");
        assert!(fix.starts_with(char::is_uppercase), "{fix}");
        assert!(!found.ends_with('.') && !fix.ends_with('.'));
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn no_other_system_has_one() {
        assert_eq!(open().unwrap_err(), [Missing::Linux]);
    }
}
