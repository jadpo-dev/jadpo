//! OpenThread on a thread of its own (chunk MT12): the radio opened and
//! asked what it is, a network formed or joined from its dataset, and both
//! taken up again when the radio is lost and found; then, on that network,
//! the server its devices register with and the port Matter's messages come
//! and go by (chunk MT13).
//!
//! OpenThread is C++ whose state is one a process and no other thread may
//! touch, so all of it lives in one future on one thread, and nothing of
//! it leaves: the rest of Jadpo starts a [`Radio`], hears what
//! [`Happened`], reaches its devices by a [`Mesh`], and stops it.

use std::cell::{Cell, RefCell};
use std::net::{Ipv6Addr, SocketAddrV6};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::Poll;
use std::time::{Duration, Instant};

use async_io::Timer;
use futures_lite::future;
use getrandom::SysRng;
use openthread::spinel::{SpinelRadio, SpinelRadioResources};
use openthread::{
    DeviceRole, OpenThread, OtBorderRouterConfig, OtResources, OtUdpResources, Radio as _,
    UdpSocket,
};
use rand_core::UnwrapErr;
use zeroize::Zeroizing;

use crate::advert::Advert;
use crate::border::nd::Prefix;
use crate::border::{Beyond, Side, announce, packet};
use crate::given::{Given, Ways, Whose};
use crate::kept::Kept;
use crate::link::{Broken, Guard, Line};
use crate::mesh::{Mesh, Prefixes, is_locator};
use crate::probe::{self, Found, Refusal};
use crate::srp::{Registry, UPDATE_MAX};

/// How long after a radio is lost it is looked for again, doubling up to
/// [`LONGEST_WAIT`].
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// How often a device that isn't in use is looked at, without opening it,
/// to see whether it has been unplugged or plugged in.
const LOOKING: Duration = Duration::from_secs(2);

/// How often the stack's role is looked at when nothing says it changed.
const WATCHING: Duration = Duration::from_secs(1);

/// The most routers a network has before another stays a child, OpenThread's
/// own threshold: past it a new router's traffic costs the network more
/// than the route it adds is worth.
const ROUTERS: usize = 16;

/// How long the network has to answer a request to be a router before it is
/// asked again.
const ASKING: Duration = Duration::from_secs(10);

/// How long a radio being stopped has to tell the network it is no longer
/// where devices register, so they look for it afresh once the app is back,
/// nor its border router.
const LEAVING: Duration = Duration::from_millis(300);

/// Where a registration server's port is, as OpenThread's own has it, and
/// where Matter's is.
const REGISTERING: Range<u16> = 53535..53555;
const TALKING: Range<u16> = 49152..53535;

/// The buffers OpenThread has left while it has room for what it does
/// itself and for a datagram more: a whole one takes six of its 128.
const SPARE_BUFFERS: u16 = 14;

/// The buffers it has left when a packet of another network's is given it,
/// half of them all, so that Jadpo's own don't wait behind many.
const SPARE_FOR_OTHERS: u16 = 64;

/// How long such a packet waits for room, looked for this often, before it
/// is lost: as long as the radio takes to send a whole one.
const ROOM: Duration = Duration::from_millis(100);
const ROOM_AGAIN: Duration = Duration::from_millis(5);

/// The datagrams OpenThread may refuse before it is started again: each
/// takes a buffer the `openthread` crate doesn't give back.
const REFUSALS: u32 = 4;

/// The text [`OpenThread::version`] carries when OpenThread was compiled
/// with `jadpo_std::matter::OPENTHREAD_FLAGS`.
const BUILT: &str = "; OPENTHREAD;";

/// What a radio is started with.
pub struct Config {
    /// Its serial device.
    pub device: PathBuf,
    /// The active operational dataset of the network it is on, as Thread
    /// writes it: secret, and wiped as it is dropped.
    pub dataset: Zeroizing<Vec<u8>>,
    /// What its devices are reached by.
    pub mesh: Mesh,
    /// This network's border router, where Jadpo is it: what it is told of
    /// the network through.
    pub border: Option<Side>,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("device", &self.device)
            .finish_non_exhaustive()
    }
}

impl Config {
    /// The radio is on no network, for now at least.
    fn lost(&self) {
        self.mesh.lost();
        if let Some(border) = &self.border {
            border.lost();
        }
    }
}

/// What Jadpo is on the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// On it, and forwarding for no one yet.
    Child,
    Router,
    /// The router that keeps the network's list of routers.
    Leader,
}

impl Role {
    /// Its name, as Thread has it.
    pub fn name(self) -> &'static str {
        match self {
            Role::Child => "child",
            Role::Router => "router",
            Role::Leader => "leader",
        }
    }
}

/// What a radio's owner is told, none of it secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Happened {
    /// The device isn't a radio Jadpo can use, for `refusal`. Said once for
    /// each reason; it is looked for again.
    Refused(Refusal),
    /// The radio is on its network as `role`, said again when that changes.
    Joined { firmware: String, role: Role },
    /// The radio, which was in use, is lost for the reason given, and is
    /// looked for again.
    Lost(String),
    /// The radio is given up until the app restarts, for the reason given.
    Stopped(String),
}

/// How a radio is now, none of it secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub state: State,
    /// The radio's own words for its firmware, once it has given them.
    pub firmware: Option<String>,
    /// The network it is on, or is joining, or was on when it was lost.
    pub network: Option<Network>,
}

/// What a radio is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Its device is being asked what it is for the first time.
    Opening,
    /// Its device can't be used, and is looked for again.
    Refused(Refusal),
    /// It is forming or joining its network, or has fallen off it.
    Joining,
    Joined(Role),
    /// It was in use and is lost, for what is given, and is looked for
    /// again.
    Lost(String),
    /// It is given up until the app restarts.
    Stopped {
        why: String,
        /// What to do about it, as an order.
        fix: String,
    },
}

/// What a network says of itself to anyone in range of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    /// Whatever the network was named: whoever shows it takes out what a
    /// terminal would obey.
    pub name: String,
    pub channel: u8,
    pub pan_id: u16,
}

/// A radio's [`Status`], which its thread keeps and others read.
#[derive(Clone, Debug)]
struct Now(Arc<Mutex<Status>>);

impl Now {
    fn change(&self, change: impl FnOnce(&mut Status)) {
        change(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner));
    }

    fn is(&self, state: State) {
        self.change(|now| now.state = state);
    }

    /// The device was refused. One that was in use and is no longer there,
    /// or no longer answers, is lost still; for any other reason what is
    /// there is another device, or can't be asked.
    fn refused(&self, refusal: &Refusal) {
        let away = matches!(
            refusal,
            Refusal::Missing | Refusal::Silent | Refusal::Stopped | Refusal::Unopened(_)
        );
        self.change(|now| match now.state {
            State::Lost(_) if away => now.state = State::Lost(refusal.found()),
            _ => {
                *now = Status {
                    state: State::Refused(refusal.clone()),
                    firmware: None,
                    network: None,
                }
            }
        });
    }
}

/// A radio in use, or looked for, until it is stopped or dropped.
#[derive(Debug)]
pub struct Radio {
    now: Now,
    stop: async_channel::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Radio {
    /// Starts a thread that runs the radio `config` names, telling `say`
    /// what happens. A process has one radio at a time.
    pub fn start(
        config: Config,
        say: impl Fn(Happened) + Send + 'static,
    ) -> std::io::Result<Radio> {
        let (stop, stopped) = async_channel::bounded::<()>(1);
        let now = Now(Arc::new(Mutex::new(Status {
            state: State::Opening,
            firmware: None,
            network: None,
        })));
        let kept_now = now.clone();
        let thread = std::thread::Builder::new()
            .name("jadpo-thread".to_string())
            .spawn(move || {
                let run = std::panic::AssertUnwindSafe(|| {
                    let kept = Lasting::new(stopped.clone(), now.clone());
                    async_io::block_on(future::or(
                        async {
                            let _ = stopped.recv().await;
                            if kept.serving.get() {
                                Timer::after(LEAVING).await;
                            }
                        },
                        run(&config, &kept, &say),
                    ));
                });
                let failed = std::panic::catch_unwind(run).is_err();
                config.lost();
                // OpenThread's state after a panic is anyone's guess, so it
                // isn't started again.
                if failed {
                    let why = "it failed in a way that needs the app restarted";
                    now.is(State::Stopped {
                        why: why.to_string(),
                        fix: "Start the app again".to_string(),
                    });
                    say(Happened::Stopped(why.to_string()));
                }
            })?;
        Ok(Radio {
            now: kept_now,
            stop,
            thread: Some(thread),
        })
    }

    /// How it is now.
    pub fn status(&self) -> Status {
        let now = self.now.0.lock().unwrap_or_else(PoisonError::into_inner);
        now.clone()
    }

    /// Stops the radio, and waits until its device is closed.
    pub fn stop(&mut self) {
        self.stop.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Radio {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What outlasts a radio lost and found, while the app runs.
struct Lasting {
    stopped: async_channel::Receiver<()>,
    now: Now,
    /// Whether the network is told something that is to be taken back: that
    /// devices register here, or the address range it has by Jadpo.
    serving: Cell<bool>,
    registry: RefCell<Registry>,
    /// The ports of the registration server and of Matter, the same each
    /// time, so a device that knows them finds them still.
    registering: u16,
    talking: u16,
}

impl Lasting {
    fn new(stopped: async_channel::Receiver<()>, now: Now) -> Lasting {
        Lasting {
            stopped,
            now,
            serving: Cell::new(false),
            registry: RefCell::default(),
            registering: port(&REGISTERING),
            talking: port(&TALKING),
        }
    }
}

/// The IPv6 addresses of the machine's interfaces, with their networks'
/// lengths, and apart from them those of the interface `own`: the Thread
/// network's own prefix is on it, which isn't another network's.
type Networks = (Vec<(Ipv6Addr, u8)>, Vec<Ipv6Addr>);

fn networks(own: Option<u32>) -> std::io::Result<Networks> {
    Ok(parted(if_addrs::get_if_addrs()?, own))
}

fn parted(all: Vec<if_addrs::Interface>, own: Option<u32>) -> Networks {
    let (mut others, mut owned) = (Vec::new(), Vec::new());
    for one in all {
        match one.addr {
            if_addrs::IfAddr::V6(v6) if own.is_some() && one.index == own => owned.push(v6.ip),
            if_addrs::IfAddr::V6(v6) => others.push((v6.ip, v6.prefixlen)),
            if_addrs::IfAddr::V4(_) => {}
        }
    }
    (others, owned)
}

/// One of `ports`, at random where the system gives any randomness.
fn port(ports: &Range<u16>) -> u16 {
    let mut random = [0; 2];
    let _ = getrandom::fill(&mut random);
    let many = ports.end.saturating_sub(ports.start).max(1);
    ports.start + u16::from_le_bytes(random) % many
}

/// Runs the radio until dropped.
async fn run(config: &Config, lasting: &Lasting, say: &impl Fn(Happened)) {
    if !OpenThread::version().contains(BUILT) {
        let why = "OpenThread was compiled without Jadpo's settings".to_string();
        let fix = "Build the app again from an empty target folder".to_string();
        say(Happened::Stopped(format!("{why}. {fix}")));
        lasting.now.is(State::Stopped { why, fix });
        return;
    }
    let mut kept = Kept::default();
    let mut refused = None;
    let mut wait = FIRST_WAIT;
    loop {
        let refusal = match probe::opened(&config.device).await {
            Ok((port, found)) => {
                refused = None;
                lasting.now.change(|now| {
                    now.state = State::Joining;
                    now.firmware = Some(found.firmware.clone());
                });
                let started = Instant::now();
                let why = on(port, &found, config, lasting, &mut kept, say).await;
                config.lost();
                lasting.serving.set(false);
                lasting.now.is(State::Lost(why.clone()));
                say(Happened::Lost(why));
                // One that keeps failing as it starts isn't tried in a rush.
                if started.elapsed() > LONGEST_WAIT {
                    wait = FIRST_WAIT;
                }
                None
            }
            Err(refusal) => Some(refusal),
        };
        if let Some(refusal) = refusal {
            let other = refusal.is_other();
            lasting.now.refused(&refusal);
            if refused.as_ref() != Some(&refusal) {
                say(Happened::Refused(refusal.clone()));
                refused = Some(refusal);
            }
            if other {
                replugged(&config.device).await;
                wait = FIRST_WAIT;
                continue;
            }
        }
        // One plugged in again is taken up at once, however long it was
        // away, and one whose permissions change is asked again.
        let changed = async {
            replugged(&config.device).await;
            true
        };
        let waited = async {
            Timer::after(wait).await;
            false
        };
        wait = if future::or(changed, waited).await {
            FIRST_WAIT
        } else {
            (wait * 2).min(LONGEST_WAIT)
        };
    }
}

/// Waits until the device at `path` is gone, or there, or another is.
async fn replugged(path: &Path) {
    use std::os::unix::fs::MetadataExt as _;
    let seen = || {
        let about = std::fs::metadata(path).ok()?;
        Some((about.ino(), about.rdev(), about.ctime(), about.ctime_nsec()))
    };
    let first = seen();
    while seen() == first {
        Timer::after(LOOKING).await;
    }
}

/// Runs the network over the radio on `port` until the radio is lost: why.
async fn on(
    port: crate::port::Port,
    found: &Found,
    config: &Config,
    lasting: &Lasting,
    kept: &mut Kept,
    say: &impl Fn(Happened),
) -> String {
    let broken = Rc::new(Broken::default());
    let mut room: Box<SpinelRadioResources> = Box::default();
    let mut radio = SpinelRadio::new(Line::new(port, &broken), &mut room);
    let Ok(caps) = radio.init().await else {
        return "it stopped answering as it was started".to_string();
    };
    broken.started();
    let mut random = UnwrapErr(SysRng);
    // OpenThread shows this address to nobody: the one on the air is its
    // own, random and kept with the rest of what it keeps.
    let mut eui64 = [0; 8];
    if getrandom::fill(&mut eui64).is_err() {
        return "the system gave no random numbers".to_string();
    }
    let has_network = kept.has_network();
    let mut resources = Box::new(OtResources::new());
    let mut sockets: Box<OtUdpResources<2, UPDATE_MAX>> = Box::default();
    let thread = OpenThread::new_with_udp(
        eui64,
        &caps,
        &mut random,
        kept,
        &mut resources,
        &mut sockets,
    );
    let thread = match thread {
        Ok(thread) => thread,
        Err(error) => return format!("OpenThread didn't start ({error})"),
    };
    let begun = if has_network {
        Ok(())
    } else {
        thread.set_active_dataset_tlv(&config.dataset)
    }
    .and_then(|()| thread.enable_ipv6(true))
    .and_then(|()| thread.enable_thread(true));
    if let Err(error) = begun {
        return format!("OpenThread didn't take the network's dataset ({error})");
    }
    let bind = |port| {
        let every = SocketAddrV6::new(Ipv6Addr::UNSPECIFIED, port, 0, 0);
        UdpSocket::bind(thread.clone(), &every)
    };
    let (Ok(registering), Ok(talking)) = (bind(lasting.registering), bind(lasting.talking)) else {
        return "OpenThread has no room for its ports".to_string();
    };
    let on = On {
        thread: &thread,
        mesh: &config.mesh,
        lasting,
        border: config.border.as_ref(),
        given: RefCell::default(),
        ways: RefCell::default(),
        advert: RefCell::default(),
        refused: Cell::new(0),
    };
    let running = async { thread.run(Guard::new(radio, &broken)).await };
    let ends = [
        Box::pin(broken.wait()) as Pin<Box<dyn Future<Output = String>>>,
        Box::pin(running),
        Box::pin(async {
            on.watch(found, say).await;
            String::new()
        }),
        Box::pin(on.register(&registering)),
        Box::pin(on.hear(&talking)),
        Box::pin(on.send(&talking)),
        Box::pin(on.pass_out()),
        Box::pin(on.pass_in()),
        Box::pin(on.leave()),
    ];
    first(ends).await
}

/// Runs all of `futures` until one ends: what it gives. Those first in the
/// list are looked at first.
async fn first<const N: usize>(
    mut futures: [Pin<Box<dyn Future<Output = String> + '_>>; N],
) -> String {
    std::future::poll_fn(|context| {
        for future in &mut futures {
            if let Poll::Ready(why) = future.as_mut().poll(context) {
                return Poll::Ready(why);
            }
        }
        Poll::Pending
    })
    .await
}

/// OpenThread running over a radio, and what is done with it.
struct On<'a, 'ot> {
    thread: &'a OpenThread<'ot>,
    mesh: &'a Mesh,
    lasting: &'a Lasting,
    border: Option<&'a Side>,
    /// The address range it has by Jadpo, as its border router.
    given: RefCell<Given>,
    /// What it reaches through Jadpo.
    ways: RefCell<Ways>,
    advert: RefCell<Advert>,
    /// The datagrams OpenThread has refused.
    refused: Cell<u32>,
}

impl On<'_, '_> {
    /// Answers devices registering, whatever they say.
    async fn register(&self, socket: &UdpSocket<'_>) -> String {
        let mut room = vec![0; UPDATE_MAX];
        loop {
            let ends = self.lasting.registry.borrow().ends();
            let ended = async {
                match ends {
                    Some(ends) => Timer::at(ends).await,
                    None => future::pending().await,
                };
                None
            };
            let heard = async { Some(socket.recv(&mut room).await) };
            let heard = future::or(heard, ended).await;
            let now = Instant::now();
            let Some(prefixes) = self.mesh.prefixes() else {
                continue;
            };
            let mut answer = None;
            match heard {
                None => self.lasting.registry.borrow_mut().expire(now),
                Some(Ok((length, local, peer))) if prefixes.hold(peer.ip()) => {
                    let message = room.get(..length).unwrap_or_default();
                    let mut registry = self.lasting.registry.borrow_mut();
                    answer = registry
                        .update(message, now, |address| prefixes.can_register(address))
                        .map(|answer| (answer, local, peer));
                }
                Some(Ok(_)) => continue,
                Some(Err(error)) => return format!("OpenThread stopped receiving ({error})"),
            }
            let registered = self.lasting.registry.borrow().matter(now);
            self.mesh.register(registered);
            self.publish();
            if let Some((answer, local, peer)) = answer
                && let Some(why) = self.put(socket, &answer, Some(&local), &peer).await
            {
                return why;
            }
        }
    }

    /// Hands on what devices send to Matter's port.
    async fn hear(&self, socket: &UdpSocket<'_>) -> String {
        let mut room = vec![0; UPDATE_MAX];
        loop {
            match socket.recv(&mut room).await {
                Ok((length, _, peer)) => {
                    let on = self.mesh.prefixes();
                    if on.is_some_and(|on| on.hold(peer.ip()))
                        && let Some(data) = room.get(..length)
                    {
                        self.mesh.hear((peer, data.to_vec()));
                    }
                }
                Err(error) => return format!("OpenThread stopped receiving ({error})"),
            }
        }
    }

    /// Sends what is to be sent to devices.
    async fn send(&self, socket: &UdpSocket<'_>) -> String {
        loop {
            let (peer, data) = self.mesh.to_send().await;
            if let Some(why) = self.put(socket, &data, None, &peer).await {
                return why;
            }
        }
    }

    /// Gives OpenThread a datagram to send, or loses it when there is no
    /// room: why OpenThread is to be started again, if it is.
    async fn put(
        &self,
        socket: &UdpSocket<'_>,
        data: &[u8],
        from: Option<&SocketAddrV6>,
        to: &SocketAddrV6,
    ) -> Option<String> {
        if self.role().is_none() || to.port() == 0 || self.thread.buffer_info().free < SPARE_BUFFERS
        {
            return None;
        }
        if let Err(error) = socket.send(data, from, to).await {
            self.refused.set(self.refused.get() + 1);
            if self.refused.get() >= REFUSALS {
                return Some(format!("OpenThread stopped sending ({error})"));
            }
        }
        None
    }

    /// Hands on what devices send to other networks, for its border router
    /// to pass on or refuse.
    async fn pass_out(&self) -> String {
        let Some(border) = self.border else {
            return future::pending().await;
        };
        self.thread.enable_ipv6_rx(true);
        let mut room = [0; packet::PACKET_MAX];
        loop {
            match self.thread.rx(&mut room).await {
                Ok(length) => {
                    let packet = room.get(..length).unwrap_or_default();
                    if self.leaves(border, packet) {
                        border.leave(packet.to_vec());
                    }
                }
                Err(error) => return format!("OpenThread stopped receiving ({error})"),
            }
        }
    }

    /// Whether a packet is one a device sends to another network: OpenThread
    /// gives all it hears that isn't its own alone, its network's chatter
    /// among it.
    fn leaves(&self, border: &Side, packet: &[u8]) -> bool {
        let (Some(network), Some(header)) = (border.network(), packet::header(packet)) else {
            return false;
        };
        let stays = header.to.is_multicast()
            || header.to.is_unicast_link_local()
            || Prefix::of(header.to) == network.route
            || self
                .mesh
                .prefixes()
                .is_none_or(|on| on.is_mesh_local(&header.to));
        Prefix::of(header.from) == network.route && !stays
    }

    /// Gives OpenThread the packets its border router passes on, once there
    /// is room for each.
    async fn pass_in(&self) -> String {
        let Some(border) = self.border else {
            return future::pending().await;
        };
        loop {
            let packet = border.next_in().await;
            let late = Instant::now() + ROOM;
            while self.thread.buffer_info().free < SPARE_FOR_OTHERS && Instant::now() < late {
                Timer::after(ROOM_AGAIN).await;
            }
            // What it can't take it has let go of, and is lost.
            if self.role().is_some() && self.thread.buffer_info().free >= SPARE_FOR_OTHERS {
                let _ = self.thread.tx(&packet);
            }
        }
    }

    /// Once the radio is being stopped, says it is no longer where devices
    /// register.
    async fn leave(&self) -> String {
        let _ = self.lasting.stopped.recv().await;
        self.advert.borrow_mut().withdraw(self.thread);
        self.ways.borrow_mut().withdraw(self.thread);
        self.given.borrow_mut().withdraw(self.thread);
        // The rest runs on until the radio's own thread ends it.
        future::pending().await
    }

    fn role(&self) -> Option<Role> {
        match self.thread.device_role() {
            DeviceRole::Child => Some(Role::Child),
            DeviceRole::Router => Some(Role::Router),
            DeviceRole::Leader => Some(Role::Leader),
            _ => None,
        }
    }

    /// Tells the rest of Jadpo which addresses are the network's, and the
    /// network that its devices register here.
    fn serve(&self) {
        let mesh_local = self.thread.mesh_local_prefix();
        let mut there = Vec::new();
        let _ = self.thread.netdata_get_on_mesh_prefixes(|one| {
            there.extend(one);
            Ok(())
        });
        self.route(&there);
        let others = there.iter().filter(|one| one.on_mesh);
        let others: Vec<_> = others.map(|one| one.prefix).collect();
        // Read each time, since an interface may come later. While they
        // can't be, nothing announced is trusted not to be one's.
        let (prefixes, mut owned) = match networks(self.border.map(Side::index)) {
            Ok((machine, owned)) => (Prefixes::new(mesh_local, &others, &machine), owned),
            Err(_) => (Prefixes::new(mesh_local, &[], &[]), Vec::new()),
        };
        let mut own = None;
        let _ = self.thread.ipv6_addrs(|address| {
            let address = address.map(|(address, _)| address);
            own = own
                .or(address
                    .filter(|address| prefixes.is_mesh_local(address) && !is_locator(address)));
            owned.extend(address);
            Ok(())
        });
        self.mesh.joined(prefixes.but(owned));
        if self.lasting.stopped.is_closed() {
            return;
        }
        let mut advert = self.advert.borrow_mut();
        match own {
            Some(own) => advert.keep(self.thread, own, self.lasting.registering),
            None => advert.withdraw(self.thread),
        }
        let given = self.given.borrow().is_said();
        self.lasting.serving.set(advert.is_said() || given);
        drop(advert);
        self.publish();
    }

    /// Has the devices registered here found on the home's network too:
    /// those of a network whose devices register with another server are
    /// that one's to say. Until it is known which, as after the radio was
    /// lost, it is as it was.
    fn publish(&self) {
        let Some(border) = self.border else {
            return;
        };
        let advert = self.advert.borrow();
        if advert.is_said() {
            border.devices(self.mesh.registered());
        } else if advert.is_anothers() {
            border.devices(Vec::new());
        }
    }

    /// As the network's border router, gives it an address range if `there`
    /// is none, and says which to route to it, and tells its devices what
    /// they reach through Jadpo. One that another border router gives is
    /// left to that one, with all there is to pass on.
    fn route(&self, there: &[OtBorderRouterConfig]) {
        let Some(border) = self.border else {
            return;
        };
        let id = self.thread.net_status().ext_pan_id;
        let (Some(id), false) = (id, self.lasting.stopped.is_closed()) else {
            return;
        };
        let network = announce::Ranges::of(id.to_be_bytes());
        let mut given = self.given.borrow_mut();
        match given.keep(self.thread, network.route, there) {
            Whose::Ours => {
                self.mesh.gives(Some(network.route));
                border.ours(network);
            }
            Whose::Anothers(range) => {
                self.mesh.gives(None);
                border.anothers(range);
            }
            Whose::Nobodys => border.lost(),
        }
        let beyond = match border.network() {
            Some(_) => border.beyond(),
            None => Beyond::default(),
        };
        let whose = self.ways.borrow_mut().keep(self.thread, &beyond);
        border.has_nat64(whose);
    }

    /// Says each change of role, has a child become a router, and keeps up
    /// with the network.
    async fn watch(&self, found: &Found, say: &impl Fn(Happened)) {
        let thread = self.thread;
        let mut last = None;
        let mut asked: Option<Instant> = None;
        loop {
            let role = self.role();
            match role {
                Some(_) => self.serve(),
                None => {
                    self.mesh.lost();
                    if let Some(border) = self.border {
                        border.lost();
                    }
                }
            }
            self.lasting.now.change(|now| {
                now.state = role.map_or(State::Joining, State::Joined);
                // Read each time, since the network can change them.
                now.network = Some(Network {
                    name: thread.network_name(str::to_string),
                    channel: thread.channel(),
                    pan_id: thread.pan_id(),
                });
            });
            if role != last {
                if let Some(role) = role {
                    say(Happened::Joined {
                        firmware: found.firmware.clone(),
                        role,
                    });
                }
                last = role;
            }
            // OpenThread would do it by itself, up to two minutes later.
            if role == Some(Role::Child) && asked.is_none_or(|asked| asked.elapsed() > ASKING) {
                let mut routers = 0;
                thread.route_table(|_| routers += 1);
                if routers < ROUTERS && thread.become_router().is_ok() {
                    asked = Some(Instant::now());
                }
            }
            future::or(thread.wait_changed(), async {
                Timer::after(WATCHING).await;
            })
            .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A prefix the network announces and Jadpo has an address of, as its
    /// border router, is the network's; one of the machine's own network
    /// never is, whether or not Jadpo is a border router.
    #[test]
    fn jadpos_own_interface_is_no_other_network() {
        let on = |name: &str, index: u32, ip: &str| if_addrs::Interface {
            name: name.to_string(),
            addr: if_addrs::IfAddr::V6(if_addrs::Ifv6Addr {
                ip: ip.parse().unwrap(),
                netmask: Ipv6Addr::UNSPECIFIED,
                prefixlen: 64,
                broadcast: None,
            }),
            index: Some(index),
            oper_status: if_addrs::IfOperStatus::Up,
            is_p2p: false,
            mac_addr: None,
        };
        let threads: Ipv6Addr = "fd00:db8:1::".parse().unwrap();
        let homes: Ipv6Addr = "fd00:db8:2::".parse().unwrap();
        let all = [
            on("eth0", 2, "fd00:db8:2::5"),
            on("jadpo0", 9, "fd00:db8:1::5"),
        ];
        for (own, holds) in [(Some(9), true), (None, false)] {
            let (machine, owned) = parted(all.to_vec(), own);
            assert_eq!(owned.len(), usize::from(own.is_some()));
            let announced = [(threads, 64), (homes, 64)];
            let prefixes = Prefixes::new([0xfd, 1, 0, 0, 0, 0, 0, 0], &announced, &machine);
            assert_eq!(prefixes.hold(&threads), holds, "{own:?}");
            assert!(!prefixes.hold(&homes), "{own:?}");
        }
    }
}
