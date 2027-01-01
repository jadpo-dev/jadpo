//! A virtual Matter device for the test rig: one process, one device on the
//! machine's network, answering on its own port with the CSA's development
//! attestation (vendor 0xFFF1, product 0x8001), so it pairs only with
//! `test_devices: true`.
//!
//! ```text
//! cargo run -p jadpo-matter --example virtual_device -- \
//!     --device plug --port 5541 --discriminator 3001 --passcode 20202021
//! ```
//!
//! `--device` picks what it is: `light` (a dimmable light), `plug` (an
//! on/off plug-in unit), `metering_plug` (a plug that is also an electrical
//! sensor, its power and energy measured), `thermostat` (heating and
//! cooling, on mains), `radiator_valve` (a heating-only thermostat on a
//! battery), `sensor` (a temperature sensor and a humidity sensor, an
//! endpoint each) or `presence_sensor` (an occupancy sensor and a light
//! sensor, an endpoint each, its hold time and sensitivity writable), which
//! also says where people are as Aqara's sensors do, once it is asked.
//!
//! It prints one JSON line on stdout as it starts, with its port and its
//! codes, and one each time its fabric table changes, so a test can see
//! which fabrics it holds:
//!
//! ```text
//! {"ready":true,"port":5541,"discriminator":3001,"passcode":20202021,"manual_code":"…","qr_code":"MT:…"}
//! {"fabrics":[{"index":1,"fabric_id":"5A3C9E01D2F4B687","node_id":"0000000000000002","instance":"0123456789ABCDEF-0000000000000002","vendor_id":65521,"label":"…"}]}
//! ```
//!
//! The thermostat also serves two built-in presets, `home` (heating to
//! 21 °C) and `away` (16 °C), which rs-matter's own handler doesn't, and the
//! radiator valve a child lock, the user interface configuration cluster's
//! writable `keypad_lockout`.
//!
//! It reads commands on stdin, a line each, and prints what it took of each
//! as one JSON line:
//!
//! | Command | What it does | Prints |
//! |---|---|---|
//! | `lose <n>` | The next `n` commands it is sent act and then go unanswered for a minute, as a reply lost on the network is, holding only their own exchanges. | `{"losing":n}` |
//! | `on`, `off` | Its switch is pressed: a light's or a plug's. | `{"on":true}` |
//! | `temperature <n>` | Its room or its sensor is now at `n` hundredths of a degree. | `{"temperature":n}` |
//! | `humidity <n>` | Its sensor now measures `n` hundredths of a percent. | `{"humidity":n}` |
//! | `occupied <n>` | Its sensor finds someone, `1`, or no one, `0`. | `{"occupied":n}` |
//! | `people [<number>,<across>,<away> …]` | Its sensor now places these people, in centimetres, and no others. It says so only while it has been asked to. | `{"people":n,"asked":true}` |
//! | `light <n>` | Its light sensor now measures `n`, as Matter counts light; `-1` is no value. | `{"light":n}` |
//! | `battery <n>` | Its battery is now at `n` half percents. | `{"battery":n}` |
//! | `window` | Its pairing window opens again, for another controller. | `{"window":true}` |
//! | `advertise` | It starts to advertise on the Bluetooth adapter it was given. | `{"advertising":true}` |
//! | `quiet` | It takes back what it registered on that adapter. | `{"quiet":true}` |
//!
//! `--keep <file>` keeps its fabrics and its switch's state in a file, so
//! that stopped and started again it is the same device; it then opens its
//! pairing window only while it holds no fabric. `--switch <on|off>` starts
//! it switched on or off, whatever it was, and `--software <version>` names
//! its software. `--max-interval <seconds>` lets it take a subscription's
//! longest silence as short as that, where it otherwise takes at least 40
//! seconds. `--not-loopback` has it hear nothing sent to the machine's
//! loopback addresses, as a device that isn't on this machine wouldn't.
//!
//! `--busy <n>` answers the first `n` tries to pair with it that it is busy,
//! as a device pairing with someone else does, and `--cuts-short <n>` ends
//! the first `n` before the passcode is tried, as one that has lost its place
//! does. It prints `{"asked":n}` at the `n`th try to pair with it. Each
//! asker's tries are counted apart, by the port it asks from: another test's
//! controller, looking for a device by the four bits of a manual code, may
//! find this one and ask it too.
//!
//! Four flags make it hostile, as anything on the network may be:
//!
//! - `--iterations <n>` answers a pairing with `n` rounds of key derivation,
//!   whatever it uses itself.
//! - `--disowns` answers every request for an operational session that it
//!   shares no fabric with the asker, which it says unsigned, though it holds
//!   the fabric still.
//! - `--silent` advertises it on the network and answers nothing there.
//! - `--endless` gives a thermostat's list of presets no end.
//!
//! `--deaf-after-pairing-ms <ms>` makes it ignore every message for that
//! long from the first that comes once a new fabric's certificate is
//! installed, as a device that drops off the network mid-pairing does, so
//! a test can stop a server between the certificate and
//! `CommissioningComplete`.
//!
//! `--bluetooth <where>` makes it a device out of its box: a plug on no
//! network, found over Bluetooth and given one. `<where>` is the Bluetooth
//! adapter it advertises on, such as `hci1`, on Linux with BlueZ; or
//! `rig`, a TCP port on this machine that stands in for Bluetooth
//! (`jadpo_matter::Bluetooth::Rig`), which its first line then names.
//!
//! ```text
//! {"ready":true,"bluetooth":"127.0.0.1:52114",…}
//! {"wifi":{"ssid":"…","password":"…"}}
//! {"thread":"0e08…"}
//! ```
//!
//! On an adapter it advertises once told to, so that a test can have the
//! scan begin first. A radio is heard several times a second, but the
//! Linux kernel's virtual controllers pass an advertisement on once, as it
//! starts or as a scan does, and Linux drops one that comes before it has
//! noted that the scan began. It advertises again after each connection, so
//! it is told to be quiet before it is stopped: BlueZ 5.72 keeps for good
//! an advertisement whose program goes as it registers it, and an adapter
//! has room for three.
//!
//! It answers on this machine's network only once it is told to join one,
//! printing the name and password it was given, and joins whatever they
//! are. Four flags change that:
//!
//! - `--needs thread` makes it a device that joins a Thread network: it
//!   prints the dataset it was given, in hexadecimal, and is then on this
//!   machine's network as a device behind a border router is.
//! - `--thread <program> <serial device>` puts it, once it has joined, on
//!   the Thread network it was given, by the radio at that device, and not on
//!   this machine's: the program, jadpo-thread's example `thread_device`,
//!   registers its services there and carries its messages.
//! - `--both-ways` keeps that one on this machine's network too, as a device
//!   that a border router of the same network serves is.
//! - `--unwelcome` has the network refuse its password, or its key.
//! - `--leaves` drops Bluetooth as it joins, before it says that it has, as
//!   a device whose radio does one at a time.
//!
//! Built on rs-matter 0.5.1's own device side (Apache-2.0): the wiring of
//! its `tests/src/bin/thermostat_tests.rs` (a `Matter`, an
//! `InteractionModel` and a `DefaultResponder` over one UDP socket), its
//! `examples/src/bin/dimmable_light.rs` and its cluster handlers; the mDNS
//! responder is its `tests/src/common/mdns.rs`, Bonjour on a Mac and
//! rs-matter's own on Linux.

use core::cell::Cell;
use core::pin::pin;

use std::net::{TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{
    AtomicBool, AtomicI16, AtomicI32, AtomicU8, AtomicU16, AtomicU32, Ordering,
};

use async_io::Async;
use futures_lite::{AsyncReadExt as _, AsyncWriteExt as _};

use rs_matter::basic_info::BasicInfoConfig;
use rs_matter::crypto::{Crypto, default_crypto};
use rs_matter::dm::clusters::app::elec_energy_meas::{
    self, ElecEnergyMeasHooks, EnergyMeasurement, Timestamp,
};
use rs_matter::dm::clusters::app::elec_pwr_meas::{self, ElecPwrMeasHooks, PowerModeEnum};
use rs_matter::dm::clusters::app::level_control::{
    self, LevelControlHooks, test::TestLevelControlDeviceLogic,
};
use rs_matter::dm::clusters::app::measurement::{MeasurementAccuracy, MeasurementAccuracyRange};
use rs_matter::dm::clusters::app::on_off::{self, EffectVariantEnum, NoLevelControl, OnOffHooks};
use rs_matter::dm::clusters::app::power_topology::{self, PowerTopologyHandler};
use rs_matter::dm::clusters::app::thermostat::{
    self, ControlSequenceOfOperationEnum, OutOfBandMessage, RelayStateBitmap, SystemModeEnum,
    ThermostatHooks,
};
use rs_matter::dm::clusters::decl::basic_information as basic_cluster;
use rs_matter::dm::clusters::decl::boolean_state_configuration as sensitivity_cluster;
use rs_matter::dm::clusters::decl::globals::MeasurementTypeEnum;
use rs_matter::dm::clusters::decl::illuminance_measurement as light_cluster;
use rs_matter::dm::clusters::decl::occupancy_sensing::{
    self as occupancy_cluster, OccupancyBitmap, OccupancySensorTypeBitmap, OccupancySensorTypeEnum,
};
use rs_matter::dm::clusters::decl::on_off as on_off_cluster;
use rs_matter::dm::clusters::decl::operational_credentials as credentials_cluster;
use rs_matter::dm::clusters::decl::power_source::{
    self as power_source_cluster, BatChargeLevelEnum, BatReplaceabilityEnum, PowerSourceStatusEnum,
};
use rs_matter::dm::clusters::decl::relative_humidity_measurement as humidity_cluster;
use rs_matter::dm::clusters::decl::temperature_measurement as temperature_cluster;
use rs_matter::dm::clusters::decl::thermostat::{
    self as thermostat_cluster, ClusterHandler as _, PresetScenarioEnum,
};
use rs_matter::dm::clusters::decl::thermostat_user_interface_configuration::{
    self as controls_cluster, KeypadLockoutEnum, TemperatureDisplayModeEnum,
};
use rs_matter::dm::clusters::desc::{self, ClusterHandler as _};
use rs_matter::dm::clusters::net_comm::{
    NetCtl, NetCtlError, NetworkScanInfo, NetworkType, WirelessCreds,
};
use rs_matter::dm::clusters::thread_diag::ThreadDiag;
use rs_matter::dm::clusters::wifi_diag::{WifiDiag, WirelessDiag};
use rs_matter::dm::devices::test::{DAC_PRIVKEY, TEST_DEV_ATT, TEST_DEV_DET};
use rs_matter::dm::devices::{
    DEV_TYPE_DIMMABLE_LIGHT, DEV_TYPE_ELECTRICAL_SENSOR, DEV_TYPE_HUMIDITY_SENSOR,
    DEV_TYPE_LIGHT_SENSOR, DEV_TYPE_OCCUPANCY_SENSOR, DEV_TYPE_ON_OFF_PLUG_IN_UNIT,
    DEV_TYPE_POWER_SOURCE, DEV_TYPE_TEMPERATURE_SENSOR, DEV_TYPE_THERMOSTAT,
};
use rs_matter::dm::endpoints;
use rs_matter::dm::networks::wireless::{
    NetCtlState, NetCtlWithStatusImpl, ThreadNetworks, WifiNetworks,
};
use rs_matter::dm::networks::{NetChangeNotif, SysNetifs};
use rs_matter::dm::{
    Access, Async as AsyncHandler, AsyncHandler as Handles, AttrChangeNotifier, Cluster, Command,
    Dataver, EVENT_DATA_TAG, Endpoint, Event, EventEmitter as _, HandlerContext, InvokeContext,
    InvokeReply, LifecycleOp, MatchContext, Metadata, Node, NonBlockingHandler, ReadContext,
    ReadReply, Reply, WriteContext,
};
use rs_matter::error::{Error, ErrorCode};
use rs_matter::im::{EventPriority, InteractionModel, InteractionModelState};
use rs_matter::pairing::DiscoveryCapabilities;
use rs_matter::pairing::qr::{CommFlowType, QrPayload, no_optional_data};
use rs_matter::persist::{FileKvBlobStore, KvBlobStore};
use rs_matter::respond::DefaultResponder;
use rs_matter::sc::pase::{
    MAX_COMM_WINDOW_TIMEOUT_SECS, Spake2pVerifierPassword, Spake2pVerifierPasswordRef,
};
use rs_matter::tlv::{Nullable, TLVBuilderParent, TLVTag, TLVWrite, Utf8StrBuilder};
use rs_matter::transport::MatterBuffers;
#[cfg(target_os = "linux")]
use rs_matter::transport::network::btp::bluez;
use rs_matter::transport::network::btp::{AdvData, Btp};
use rs_matter::transport::network::{Address, BtAddr, ChainedNetwork, NetworkReceive, NetworkSend};
use rs_matter::utils::futures::{Coalesce, select4};
use rs_matter::utils::init::InitMaybeUninit;
use rs_matter::utils::sync::blocking::Mutex;
use rs_matter::utils::timers::{Duration, Instant, Timer};
use rs_matter::{
    BasicCommData, Matter, attributes, clusters, commands, devices, events, root_endpoint, with,
};

use static_cell::StaticCell;

static MATTER: StaticCell<Matter> = StaticCell::new();
static BUFFERS: StaticCell<MatterBuffers> = StaticCell::new();
static STATE: StaticCell<InteractionModelState> = StaticCell::new();

/// How many of the commands it is sent next go unanswered: `lose <n>`.
static LOSE: AtomicU32 = AtomicU32::new(0);

/// What it measures, in Matter's units: hundredths of a degree and of a
/// percent, and half percents of battery.
static TEMPERATURE: AtomicI16 = AtomicI16::new(0);
static HUMIDITY: AtomicU16 = AtomicU16::new(4500);
static BATTERY: AtomicU8 = AtomicU8::new(160);

/// Whether its sensor finds someone, and the light it measures as Matter
/// counts it, 100 lux until it is told another; -1 is no value.
static OCCUPIED: AtomicBool = AtomicBool::new(false);
static LIGHT: AtomicI32 = AtomicI32::new(20_001);

/// A channel from the thread reading stdin to the device's own.
type Line<T> = LazyLock<(async_channel::Sender<T>, async_channel::Receiver<T>)>;

/// Its switch, pressed: on or off.
static PRESSED: Line<bool> = LazyLock::new(async_channel::unbounded);

/// That it is to advertise over Bluetooth.
static ADVERTISE: Line<()> = LazyLock::new(async_channel::unbounded);

/// The Thread network it was given, in hexadecimal.
static DATASET: Line<String> = LazyLock::new(async_channel::unbounded);

/// That it is to leave its Bluetooth adapter.
static QUIET: Line<()> = LazyLock::new(async_channel::unbounded);

/// What else it was told.
static TOLD: Line<Told> = LazyLock::new(async_channel::unbounded);

enum Told {
    /// An attribute changed, by its endpoint, cluster and id.
    Changed(u16, u32, u32),
    /// The people it now places: each one's number, and how far across and
    /// away.
    People(Vec<(u8, i16, i16)>),
    /// To open its pairing window again.
    Window,
}

/// How long a command it loses holds its exchange.
const LOST_FOR: Duration = Duration::from_secs(60);

/// How long it has to say it is leaving a fabric before it does.
const SAYS_LEAVE_FOR: Duration = Duration::from_millis(1500);

/// The endpoint each device's first part is on; the sensor's humidity is on
/// the next.
const PART: u16 = 1;
const SECOND_PART: u16 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Light,
    Plug,
    MeteringPlug,
    Thermostat,
    RadiatorValve,
    Sensor,
    PresenceSensor,
}

impl Kind {
    fn parse(text: &str) -> Option<Kind> {
        Some(match text {
            "light" => Kind::Light,
            "plug" => Kind::Plug,
            "metering_plug" => Kind::MeteringPlug,
            "thermostat" => Kind::Thermostat,
            "radiator_valve" => Kind::RadiatorValve,
            "sensor" => Kind::Sensor,
            "presence_sensor" => Kind::PresenceSensor,
            _ => return None,
        })
    }

    fn product(self) -> &'static str {
        match self {
            Kind::Light => "Virtual light",
            Kind::Plug => "Virtual plug",
            Kind::MeteringPlug => "Virtual metering plug",
            Kind::Thermostat => "Virtual thermostat",
            Kind::RadiatorValve => "Virtual radiator valve",
            Kind::Sensor => "Virtual sensor",
            Kind::PresenceSensor => "Virtual presence sensor",
        }
    }

    /// The device type its commissionable advertisement names.
    fn advertised(self) -> u16 {
        match self {
            Kind::Light => DEV_TYPE_DIMMABLE_LIGHT.dtype,
            Kind::Plug | Kind::MeteringPlug => DEV_TYPE_ON_OFF_PLUG_IN_UNIT.dtype,
            Kind::Thermostat | Kind::RadiatorValve => DEV_TYPE_THERMOSTAT.dtype,
            Kind::Sensor => DEV_TYPE_TEMPERATURE_SENSOR.dtype,
            Kind::PresenceSensor => DEV_TYPE_OCCUPANCY_SENSOR.dtype,
        }
    }
}

struct Args {
    kind: Kind,
    port: u16,
    not_loopback: bool,
    discriminator: u16,
    passcode: u32,
    deaf_after_pairing_ms: u64,
    keep: Option<PathBuf>,
    switch: Option<bool>,
    software: String,
    max_interval: Option<u16>,
    iterations: Option<u32>,
    disowns: bool,
    silent: bool,
    busy: u32,
    cuts_short: u32,
    bluetooth: Option<String>,
    needs_thread: bool,
    /// The program that runs its Thread radio, and the radio's device.
    thread: Option<(PathBuf, PathBuf)>,
    both_ways: bool,
}

/// Whether it is on the network, as a device out of its box isn't yet.
static JOINED: AtomicBool = AtomicBool::new(true);

/// Whether the network refuses its password: `--unwelcome`.
static UNWELCOME: AtomicBool = AtomicBool::new(false);

/// Whether it drops Bluetooth as it joins: `--leaves`.
static LEAVES: AtomicBool = AtomicBool::new(false);

/// Whether a thermostat's presets have no end: `--endless`.
static ENDLESS: AtomicBool = AtomicBool::new(false);

impl Args {
    fn parse() -> Result<Args, String> {
        let mut kind = None;
        let mut port = 5540;
        let mut not_loopback = false;
        let mut discriminator = 3840;
        let mut passcode = 20202021;
        let mut deaf_after_pairing_ms = 0;
        let mut keep = None;
        let mut switch = None;
        let mut software = "1.0".to_string();
        let mut max_interval = None;
        let mut iterations = None;
        let mut disowns = false;
        let mut silent = false;
        let mut busy = 0;
        let mut cuts_short = 0;
        let mut bluetooth = None;
        let mut needs_thread = false;
        let mut thread = None;
        let mut both_ways = false;
        let mut words = std::env::args().skip(1);
        while let Some(word) = words.next() {
            let mut value = || words.next().ok_or(format!("{word} needs a value"));
            match word.as_str() {
                "--device" => {
                    let text = value()?;
                    kind = Some(Kind::parse(&text).ok_or(format!("no device `{text}`"))?);
                }
                "--port" => port = value()?.parse().map_err(|_| "--port is a number")?,
                "--not-loopback" => not_loopback = true,
                "--discriminator" => {
                    discriminator = value()?
                        .parse()
                        .map_err(|_| "--discriminator is a number")?
                }
                "--passcode" => {
                    passcode = value()?.parse().map_err(|_| "--passcode is a number")?
                }
                "--deaf-after-pairing-ms" => {
                    deaf_after_pairing_ms = value()?
                        .parse()
                        .map_err(|_| "--deaf-after-pairing-ms is a number")?
                }
                "--keep" => keep = Some(PathBuf::from(value()?)),
                "--switch" => {
                    switch = Some(match value()?.as_str() {
                        "on" => true,
                        "off" => false,
                        _ => return Err("--switch is on or off".into()),
                    })
                }
                "--software" => software = value()?,
                "--max-interval" => {
                    max_interval = Some(
                        value()?
                            .parse()
                            .map_err(|_| "--max-interval is a number of seconds")?,
                    )
                }
                "--iterations" => {
                    iterations = Some(
                        value()?
                            .parse()
                            .map_err(|_| "--iterations is a number of rounds")?,
                    )
                }
                "--disowns" => disowns = true,
                "--silent" => silent = true,
                "--busy" => {
                    busy = value()?
                        .parse()
                        .map_err(|_| "--busy is a number of tries")?
                }
                "--cuts-short" => {
                    cuts_short = value()?
                        .parse()
                        .map_err(|_| "--cuts-short is a number of tries")?
                }
                "--endless" => ENDLESS.store(true, Ordering::SeqCst),
                "--bluetooth" => bluetooth = Some(value()?),
                "--thread" => {
                    let program = value()?.into();
                    thread = Some((program, value()?.into()));
                }
                "--both-ways" => both_ways = true,
                "--needs" => {
                    needs_thread = match value()?.as_str() {
                        "thread" => true,
                        "wifi" => false,
                        _ => return Err("--needs is wifi or thread".into()),
                    }
                }
                "--unwelcome" => UNWELCOME.store(true, Ordering::SeqCst),
                "--leaves" => LEAVES.store(true, Ordering::SeqCst),
                other => return Err(format!("unknown argument `{other}`")),
            }
        }
        if discriminator > 0xFFF {
            return Err("--discriminator is at most 4095".into());
        }
        if bluetooth.is_some() {
            if kind != Some(Kind::Plug) {
                return Err("--bluetooth goes with --device plug".into());
            }
            JOINED.store(false, Ordering::SeqCst);
        }
        Ok(Args {
            kind: kind.ok_or("--device is required")?,
            port,
            not_loopback,
            discriminator,
            passcode,
            deaf_after_pairing_ms,
            keep,
            switch,
            software,
            max_interval,
            iterations,
            disowns,
            silent,
            busy,
            cuts_short,
            bluetooth,
            needs_thread,
            thread,
            both_ways,
        })
    }
}

fn main() {
    let args = match Args::parse() {
        Ok(args) => args,
        Err(problem) => {
            eprintln!("virtual_device: {problem}");
            std::process::exit(2);
        }
    };
    // rs-matter's futures are large, unoptimised especially.
    let device = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || run(args))
        .expect("the device's thread starts");
    match device.join() {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            eprintln!("virtual_device: {error:?}");
            std::process::exit(1);
        }
        Err(_) => std::process::exit(1),
    }
}

type Rng = rand_core::UnwrapErr<getrandom::SysRng>;

/// What the device keeps while it is stopped: a file's, or nothing.
struct Store(Option<FileKvBlobStore>);

impl KvBlobStore for Store {
    fn load<'a>(&mut self, key: u16, buf: &'a mut [u8]) -> Result<Option<&'a [u8]>, Error> {
        match &mut self.0 {
            Some(file) => KvBlobStore::load(file, key, buf),
            None => Ok(None),
        }
    }

    fn store(&mut self, key: u16, data: &[u8], buf: &mut [u8]) -> Result<(), Error> {
        match &mut self.0 {
            Some(file) => KvBlobStore::store(file, key, data, buf),
            None => Ok(()),
        }
    }

    fn remove(&mut self, key: u16, buf: &mut [u8]) -> Result<(), Error> {
        match &mut self.0 {
            Some(file) => KvBlobStore::remove(file, key, buf),
            None => Ok(()),
        }
    }
}

fn run(mut args: Args) -> Result<(), Error> {
    // The socket first, so a device asked for port 0 advertises the one
    // the system gave it.
    let socket = Async::<UdpSocket>::bind(std::net::SocketAddr::V6(std::net::SocketAddrV6::new(
        std::net::Ipv6Addr::UNSPECIFIED,
        args.port,
        0,
        0,
    )))
    .map_err(|error| {
        eprintln!("virtual_device: its socket on port {}: {error}", args.port);
        ErrorCode::StdIoError
    })?;
    args.port = socket.get_ref().local_addr()?.port();
    let socket: &'static Async<UdpSocket> = Box::leak(Box::new(socket));
    let serial: &'static str =
        Box::leak(format!("JADPO-{:04}", args.discriminator).into_boxed_str());
    let software: &'static str = Box::leak(args.software.clone().into_boxed_str());
    TEMPERATURE.store(
        if args.kind == Kind::Sensor {
            2150
        } else {
            1800
        },
        Ordering::SeqCst,
    );
    if let Some(on) = args.switch {
        let _ = PRESSED.0.try_send(on);
    }
    let details: &'static BasicInfoConfig<'static> = Box::leak(Box::new(BasicInfoConfig {
        vendor_name: "Jadpo test rig",
        product_name: args.kind.product(),
        serial_no: serial,
        unique_id: serial,
        device_name: args.kind.product(),
        device_type: Some(args.kind.advertised()),
        sw_ver_str: software,
        min_subscription_max_interval_secs: args
            .max_interval
            .unwrap_or(TEST_DEV_DET.min_subscription_max_interval_secs),
        ..TEST_DEV_DET
    }));
    let comm = BasicCommData {
        password: Spake2pVerifierPassword::new_from_ref(Spake2pVerifierPasswordRef::new(
            &args.passcode.to_le_bytes(),
        )),
        discriminator: args.discriminator,
    };
    let matter = MATTER.uninit().init_with(Matter::init(
        details,
        comm.clone().into(),
        &TEST_DEV_ATT,
        args.port,
    ));
    let kv = matter.kv(Store(args.keep.clone().map(FileKvBlobStore::new)));
    matter.startup(&kv)?;
    let crypto = default_crypto(rand_core::UnwrapErr(getrandom::SysRng), DAC_PRIVKEY);
    let mut rand = crypto.rand()?;

    let mut qr = [0u8; 128];
    let (qr, _) = QrPayload::new(
        DiscoveryCapabilities::IP,
        CommFlowType::Standard,
        comm.clone(),
        details.vid,
        details.pid,
        "",
        no_optional_data,
    )
    .as_str(&mut qr)?;
    let radio = args.bluetooth.as_deref().map(Radio::open).transpose()?;
    let ready = serde_json::json!({
        "ready": true,
        "bluetooth": radio.as_ref().map(Radio::shown),
        "port": args.port,
        "discriminator": args.discriminator,
        "passcode": args.passcode,
        "manual_code": comm.compute_pairing_code().as_str(),
        "qr_code": qr,
    });
    let device = Device {
        matter,
        crypto: &crypto,
        kv: &kv,
        args: &args,
        socket,
        radio,
    };

    match args.kind {
        Kind::Light => {
            let on_off = on_off::OnOffHandler::new(
                Dataver::new_rand(&mut rand),
                PART,
                rs_matter::persist::VENDOR_KEYS_START,
                Switch::<true>::new(),
            );
            let level = level_control::LevelControlHandler::new(
                Dataver::new_rand(&mut rand),
                PART,
                rs_matter::persist::VENDOR_KEYS_START + 1,
                TestLevelControlDeviceLogic::new(),
            );
            on_off.init(Some(&level));
            level.init(Some(&on_off));
            let node = Node {
                endpoints: &[
                    root_endpoint!(eth),
                    Endpoint::new(
                        PART,
                        devices!(DEV_TYPE_DIMMABLE_LIGHT),
                        clusters!(
                            desc::DescHandler::CLUSTER,
                            Switch::<true>::CLUSTER,
                            TestLevelControlDeviceLogic::CLUSTER
                        ),
                    ),
                ],
            };
            let model = (
                node,
                endpoints::EthSysHandlerBuilder::new()
                    .netif_diag(&SysNetifs)
                    .build(matter, rand)
                    .chain(
                        |e, c| e == PART && c == desc::DescHandler::CLUSTER.id,
                        AsyncHandler(desc::DescHandler::new(Dataver::new_rand(&mut rand)).adapt()),
                    )
                    .chain(
                        |e, c| e == PART && c == Switch::<true>::CLUSTER.id,
                        AsyncHandler(on_off::HandlerAdaptor(&on_off)),
                    )
                    .chain(
                        |e, c| e == PART && c == TestLevelControlDeviceLogic::CLUSTER.id,
                        AsyncHandler(level_control::HandlerAdaptor(&level)),
                    ),
            );
            device.serve(model, &ready)
        }
        Kind::Plug => {
            let on_off = on_off::OnOffHandler::<_, NoLevelControl>::new_standalone(
                Dataver::new_rand(&mut rand),
                PART,
                rs_matter::persist::VENDOR_KEYS_START,
                Switch::<false>::new(),
            );
            // A plug whose root endpoint is on the network `$root` names,
            // by the handler `$system` builds.
            macro_rules! plug {
                ($root:ident, $system:expr) => {{
                    let node = Node {
                        endpoints: &[
                            root_endpoint!($root),
                            Endpoint::new(
                                PART,
                                devices!(DEV_TYPE_ON_OFF_PLUG_IN_UNIT),
                                clusters!(desc::DescHandler::CLUSTER, Switch::<false>::CLUSTER),
                            ),
                        ],
                    };
                    let model = (
                        node,
                        $system
                            .netif_diag(&SysNetifs)
                            .build(matter, rand)
                            .chain(
                                |e, c| e == PART && c == desc::DescHandler::CLUSTER.id,
                                AsyncHandler(
                                    desc::DescHandler::new(Dataver::new_rand(&mut rand)).adapt(),
                                ),
                            )
                            .chain(
                                |e, c| e == PART && c == Switch::<false>::CLUSTER.id,
                                AsyncHandler(on_off::HandlerAdaptor(&on_off)),
                            ),
                    );
                    device.serve(model, &ready)
                }};
            }
            if args.bluetooth.is_none() {
                plug!(eth, endpoints::EthSysHandlerBuilder::new())
            } else if args.needs_thread {
                let state = NetCtlState::new_with_mutex();
                let radio = NetCtlWithStatusImpl::new(&state, Wireless(NetworkType::Thread));
                plug!(
                    thread,
                    endpoints::ThreadSysHandlerBuilder::new(
                        ThreadNetworks::<1>::new(),
                        &radio,
                        &radio
                    )
                )
            } else {
                let state = NetCtlState::new_with_mutex();
                let radio = NetCtlWithStatusImpl::new(&state, Wireless(NetworkType::Wifi));
                plug!(
                    wifi,
                    endpoints::WifiSysHandlerBuilder::new(WifiNetworks::<1>::new(), &radio, &radio)
                )
            }
        }
        Kind::MeteringPlug => {
            let load = Load::new();
            let on_off = on_off::OnOffHandler::<_, NoLevelControl>::new_standalone(
                Dataver::new_rand(&mut rand),
                PART,
                rs_matter::persist::VENDOR_KEYS_START,
                MeteredSwitch { load: &load },
            );
            let power = elec_pwr_meas::ElecPwrMeasHandler::new(
                Dataver::new_rand(&mut rand),
                PART,
                Meter { load: &load },
            );
            let energy = elec_energy_meas::ElecEnergyMeasHandler::new(
                Dataver::new_rand(&mut rand),
                PART,
                EnergyMeter { load: &load },
            );
            let node = Node {
                endpoints: &[
                    root_endpoint!(eth),
                    Endpoint::new(
                        PART,
                        devices!(DEV_TYPE_ON_OFF_PLUG_IN_UNIT, DEV_TYPE_ELECTRICAL_SENSOR),
                        clusters!(
                            desc::DescHandler::CLUSTER,
                            MeteredSwitch::CLUSTER,
                            power_topology::CLUSTER,
                            Meter::CLUSTER,
                            EnergyMeter::CLUSTER
                        ),
                    ),
                ],
            };
            let model = (
                node,
                endpoints::EthSysHandlerBuilder::new()
                    .netif_diag(&SysNetifs)
                    .build(matter, rand)
                    .chain(
                        |e, c| e == PART && c == desc::DescHandler::CLUSTER.id,
                        AsyncHandler(desc::DescHandler::new(Dataver::new_rand(&mut rand)).adapt()),
                    )
                    .chain(
                        |e, c| e == PART && c == MeteredSwitch::CLUSTER.id,
                        AsyncHandler(on_off::HandlerAdaptor(&on_off)),
                    )
                    .chain(
                        |e, c| e == PART && c == power_topology::CLUSTER.id,
                        AsyncHandler(
                            PowerTopologyHandler::new(Dataver::new_rand(&mut rand)).adapt(),
                        ),
                    )
                    .chain(
                        |e, c| e == PART && c == Meter::CLUSTER.id,
                        AsyncHandler(elec_pwr_meas::HandlerAdaptor(&power)),
                    )
                    .chain(
                        |e, c| e == PART && c == EnergyMeter::CLUSTER.id,
                        AsyncHandler(elec_energy_meas::HandlerAdaptor(&energy)),
                    ),
            );
            device.serve(model, &ready)
        }
        Kind::Thermostat => {
            let room = Room::new();
            let handler = thermostat::ThermostatHandler::new(
                Dataver::new_rand(&mut rand),
                PART,
                rs_matter::persist::VENDOR_KEYS_START,
                Climate { room: &room },
            );
            let presetting = Presetting::new(&handler);
            let node = Node {
                endpoints: &[
                    root_endpoint!(eth),
                    Endpoint::new(
                        PART,
                        devices!(DEV_TYPE_THERMOSTAT),
                        clusters!(desc::DescHandler::CLUSTER, CLIMATE_WITH_PRESETS),
                    ),
                ],
            };
            let model = (
                node,
                endpoints::EthSysHandlerBuilder::new()
                    .netif_diag(&SysNetifs)
                    .build(matter, rand)
                    .chain(
                        |e, c| e == PART && c == desc::DescHandler::CLUSTER.id,
                        AsyncHandler(desc::DescHandler::new(Dataver::new_rand(&mut rand)).adapt()),
                    )
                    .chain(
                        |e, c| e == PART && c == CLIMATE_WITH_PRESETS.id,
                        &presetting,
                    ),
            );
            device.serve(model, &ready)
        }
        Kind::RadiatorValve => {
            let room = Room::new();
            let handler = thermostat::ThermostatHandler::new(
                Dataver::new_rand(&mut rand),
                PART,
                rs_matter::persist::VENDOR_KEYS_START,
                Valve { room: &room },
            );
            let node = Node {
                endpoints: &[
                    root_endpoint!(eth),
                    Endpoint::new(
                        PART,
                        devices!(DEV_TYPE_THERMOSTAT, DEV_TYPE_POWER_SOURCE),
                        clusters!(
                            desc::DescHandler::CLUSTER,
                            Valve::CLUSTER,
                            <Controls as controls_cluster::ClusterHandler>::CLUSTER,
                            <Battery as power_source_cluster::ClusterHandler>::CLUSTER
                        ),
                    ),
                ],
            };
            let model = (
                node,
                endpoints::EthSysHandlerBuilder::new()
                    .netif_diag(&SysNetifs)
                    .build(matter, rand)
                    .chain(
                        |e, c| e == PART && c == desc::DescHandler::CLUSTER.id,
                        AsyncHandler(desc::DescHandler::new(Dataver::new_rand(&mut rand)).adapt()),
                    )
                    .chain(
                        |e, c| e == PART && c == Valve::CLUSTER.id,
                        AsyncHandler(thermostat::HandlerAdaptor(&handler)),
                    )
                    .chain(
                        |e, c| {
                            e == PART
                                && c == <Controls as controls_cluster::ClusterHandler>::CLUSTER.id
                        },
                        AsyncHandler(controls_cluster::HandlerAdaptor(Controls::new(
                            Dataver::new_rand(&mut rand),
                        ))),
                    )
                    .chain(
                        |e, c| {
                            e == PART
                                && c == <Battery as power_source_cluster::ClusterHandler>::CLUSTER
                                    .id
                        },
                        AsyncHandler(power_source_cluster::HandlerAdaptor(Battery {
                            dataver: Dataver::new_rand(&mut rand),
                        })),
                    ),
            );
            device.serve(model, &ready)
        }
        Kind::Sensor => {
            let node = Node {
                endpoints: &[
                    root_endpoint!(eth),
                    Endpoint::new(
                        PART,
                        devices!(DEV_TYPE_TEMPERATURE_SENSOR),
                        clusters!(
                            desc::DescHandler::CLUSTER,
                            <Thermometer as temperature_cluster::ClusterHandler>::CLUSTER
                        ),
                    ),
                    Endpoint::new(
                        SECOND_PART,
                        devices!(DEV_TYPE_HUMIDITY_SENSOR),
                        clusters!(
                            desc::DescHandler::CLUSTER,
                            <Hygrometer as humidity_cluster::ClusterHandler>::CLUSTER
                        ),
                    ),
                ],
            };
            let model = (
                node,
                endpoints::EthSysHandlerBuilder::new()
                    .netif_diag(&SysNetifs)
                    .build(matter, rand)
                    .chain(
                        |e, c| e == PART && c == desc::DescHandler::CLUSTER.id,
                        AsyncHandler(desc::DescHandler::new(Dataver::new_rand(&mut rand)).adapt()),
                    )
                    .chain(
                        |e, c| {
                            e == PART
                                && c
                                    == <Thermometer as temperature_cluster::ClusterHandler>::CLUSTER
                                        .id
                        },
                        AsyncHandler(temperature_cluster::HandlerAdaptor(Thermometer {
                            dataver: Dataver::new_rand(&mut rand),
                        })),
                    )
                    .chain(
                        |e, c| e == SECOND_PART && c == desc::DescHandler::CLUSTER.id,
                        AsyncHandler(desc::DescHandler::new(Dataver::new_rand(&mut rand)).adapt()),
                    )
                    .chain(
                        |e, c| {
                            e == SECOND_PART
                                && c == <Hygrometer as humidity_cluster::ClusterHandler>::CLUSTER.id
                        },
                        AsyncHandler(humidity_cluster::HandlerAdaptor(Hygrometer {
                            dataver: Dataver::new_rand(&mut rand),
                        })),
                    ),
            );
            device.serve(model, &ready)
        }
        Kind::PresenceSensor => {
            let node = Node {
                endpoints: &[
                    root_endpoint!(eth),
                    Endpoint::new(
                        PART,
                        devices!(DEV_TYPE_OCCUPANCY_SENSOR),
                        clusters!(
                            desc::DescHandler::CLUSTER,
                            <Presence as occupancy_cluster::ClusterHandler>::CLUSTER,
                            <Sensitivity as sensitivity_cluster::ClusterHandler>::CLUSTER,
                            LOCATOR
                        ),
                    ),
                    Endpoint::new(
                        SECOND_PART,
                        devices!(DEV_TYPE_LIGHT_SENSOR),
                        clusters!(
                            desc::DescHandler::CLUSTER,
                            <LightMeter as light_cluster::ClusterHandler>::CLUSTER
                        ),
                    ),
                ],
            };
            let model = (
                node,
                endpoints::EthSysHandlerBuilder::new()
                    .netif_diag(&SysNetifs)
                    .build(matter, rand)
                    .chain(
                        |e, c| e == PART && c == desc::DescHandler::CLUSTER.id,
                        AsyncHandler(desc::DescHandler::new(Dataver::new_rand(&mut rand)).adapt()),
                    )
                    .chain(
                        |e, c| e == PART && c == occupancy_cluster::FULL_CLUSTER.id,
                        AsyncHandler(occupancy_cluster::HandlerAdaptor(Presence {
                            dataver: Dataver::new_rand(&mut rand),
                            hold_time: AtomicU16::new(HOLD_TIME),
                        })),
                    )
                    .chain(
                        |e, c| e == PART && c == sensitivity_cluster::FULL_CLUSTER.id,
                        AsyncHandler(sensitivity_cluster::HandlerAdaptor(Sensitivity {
                            dataver: Dataver::new_rand(&mut rand),
                            level: AtomicU8::new(SENSITIVITY),
                        })),
                    )
                    .chain(
                        |e, c| e == PART && c == LOCATOR.id,
                        AsyncHandler(Locator {
                            dataver: Dataver::new_rand(&mut rand),
                        }),
                    )
                    .chain(
                        |e, c| e == SECOND_PART && c == desc::DescHandler::CLUSTER.id,
                        AsyncHandler(desc::DescHandler::new(Dataver::new_rand(&mut rand)).adapt()),
                    )
                    .chain(
                        |e, c| e == SECOND_PART && c == light_cluster::FULL_CLUSTER.id,
                        AsyncHandler(light_cluster::HandlerAdaptor(LightMeter {
                            dataver: Dataver::new_rand(&mut rand),
                        })),
                    ),
            );
            device.serve(model, &ready)
        }
    }
}

struct Device<'a, C: Crypto> {
    matter: &'a Matter<'a>,
    crypto: &'a C,
    kv: &'a rs_matter::persist::MatterKvBlobStoreAccess<'a, Store>,
    args: &'a Args,
    socket: &'a Async<UdpSocket>,
    radio: Option<Radio>,
}

impl<C: Crypto> Device<'_, C> {
    fn serve<M: Metadata, H: Handles>(
        self,
        (node, handler): (M, H),
        ready: &serde_json::Value,
    ) -> Result<(), Error> {
        let model = (node, Losing(handler));
        let matter = self.matter;
        let buffers = BUFFERS.uninit().init_with(MatterBuffers::init());
        let state = STATE.init(InteractionModelState::new());
        let im = InteractionModel::new(matter, self.crypto, buffers, model, self.kv, state);
        futures_lite::future::block_on(im.startup())?;
        let responder = DefaultResponder::new(&im);

        let socket = self.socket;
        let deaf = Deaf {
            socket,
            matter,
            silent: self.args.silent,
            not_loopback: self.args.not_loopback,
            deaf_ms: self.args.deaf_after_pairing_ms,
            fabrics: Mutex::new(Cell::new(0)),
            until: Mutex::new(Cell::new(None)),
        };

        if matter.with_state(|state| state.fabrics.iter().count()) == 0 {
            matter.open_basic_comm_window(MAX_COMM_WINDOW_TIMEOUT_SECS, self.crypto, &())?;
        }
        println!("{ready}");
        listen(self.args.kind);

        let btp = Btp::new();
        let saying = Saying {
            to: ChainedNetwork::new(Address::is_btp, &btp, socket),
            iterations: self.args.iterations,
            disowns: self.args.disowns,
            busy: self.args.busy,
            cuts_short: self.args.cuts_short,
            askers: Vec::new(),
        };
        let mut transport = pin!(matter.run(
            self.crypto,
            saying,
            ChainedNetwork::new(Address::is_btp, &btp, &deaf),
            socket
        ));
        let mut mdns = pin!(async {
            joined().await;
            let local = run_mdns(matter, self.crypto, self.args.discriminator);
            let Some((program, radio)) = &self.args.thread else {
                return local.await;
            };
            let thread = on_thread(matter, self.args.port, program, radio);
            if self.args.both_ways {
                return futures_lite::future::or(thread, local).await;
            }
            thread.await
        });
        let advertised = AdvData::new(matter.dev_det(), self.args.discriminator);
        let mut radio = pin!(async {
            match &self.radio {
                Some(radio) => radio.run(&advertised, &btp).await,
                None => core::future::pending().await,
            }
        });
        let mut respond = pin!(responder.run::<4, 4>());
        let mut model = pin!(im.run());
        let mut watch = pin!(watch_fabrics(matter));
        let mut told = pin!(async {
            loop {
                match TOLD.1.recv().await {
                    Ok(Told::Changed(endpoint, cluster, attribute)) => {
                        im.notify_attr_changed(endpoint, cluster, attribute);
                    }
                    Ok(Told::People(people)) => {
                        let asked = ASKED.load(Ordering::SeqCst);
                        if asked {
                            im.emit_event(PART, LOCATOR.id, LOCATED, EventPriority::Info, |tw| {
                                located(tw, &people)
                            })?;
                        }
                        println!(
                            "{}",
                            serde_json::json!({ "people": people.len(), "asked": asked })
                        );
                    }
                    Ok(Told::Window) => {
                        im.open_basic_comm_window(MAX_COMM_WINDOW_TIMEOUT_SECS)?;
                        println!("{}", serde_json::json!({ "window": true }));
                    }
                    Err(_) => core::future::pending::<()>().await,
                }
            }
        });
        futures_lite::future::block_on(
            select4(
                select4(&mut transport, &mut mdns, &mut respond, &mut model).coalesce(),
                &mut watch,
                &mut told,
                &mut radio,
            )
            .coalesce(),
        )
    }
}

/// The device's socket, deaf for good, or for a while after a pairing
/// installs a fabric's certificate, when the test asks for that.
struct Deaf<'a> {
    socket: &'a Async<UdpSocket>,
    matter: &'a Matter<'a>,
    silent: bool,
    not_loopback: bool,
    deaf_ms: u64,
    fabrics: Mutex<Cell<usize>>,
    until: Mutex<Cell<Option<Instant>>>,
}

impl Deaf<'_> {
    /// Whether to ignore what comes now: for `deaf_ms` from the first
    /// message after a new fabric's certificate is installed. Checked as
    /// each message comes, so the spell starts before the controller's
    /// next step reaches the device, however busy the machine is.
    fn deaf(&self) -> bool {
        if self.silent {
            return true;
        }
        if self.deaf_ms > 0 {
            let count = self.matter.with_state(|state| state.fabrics.iter().count());
            let grew = self.fabrics.lock(|seen| {
                let grew = count > seen.get();
                seen.set(count);
                grew
            });
            if grew {
                let until = Instant::now() + Duration::from_millis(self.deaf_ms);
                self.until.lock(|spell| spell.set(Some(until)));
            }
        }
        self.until
            .lock(|until| until.get().is_some_and(|until| Instant::now() < until))
    }
}

/// Whether what comes from `from` was sent to a loopback address, which is
/// then where it comes from: a Mac's loopback interface has a link-local
/// address too.
fn on_loopback(from: &std::net::SocketAddr) -> bool {
    let on = |index: u32| {
        let all = if_addrs::get_if_addrs().unwrap_or_default();
        all.iter()
            .any(|one| one.is_loopback() && one.index == Some(index))
    };
    from.ip().to_canonical().is_loopback()
        || matches!(from, std::net::SocketAddr::V6(v6) if v6.scope_id() != 0 && on(v6.scope_id()))
}

impl NetworkReceive for &Deaf<'_> {
    async fn wait_available(&mut self) -> Result<(), Error> {
        self.socket.readable().await?;
        Ok(())
    }

    async fn recv_from(&mut self, buffer: &mut [u8]) -> Result<(usize, Address), Error> {
        loop {
            let (len, from) = self.socket.recv_from(buffer).await?;
            if self.not_loopback && on_loopback(&from) {
                continue;
            }
            if JOINED.load(Ordering::SeqCst) && !self.deaf() {
                return Ok((len, Address::Udp(from)));
            }
        }
    }
}

/// Where the device sends, some of what it sends in the clear changed on its
/// way out: what a device may say before a session, which nothing signs.
struct Saying<T> {
    to: T,
    iterations: Option<u32>,
    disowns: bool,
    busy: u32,
    cuts_short: u32,
    /// Who tried to pair with it.
    askers: Vec<Asker>,
}

/// One that tried to pair with the device.
struct Asker {
    /// The port it asks from, or `None` over Bluetooth.
    port: Option<u16>,
    /// How many tries it made.
    asked: u32,
    /// The exchange of the last of them.
    asking: Asking,
}

/// An exchange in the clear: its id, and the node id the asker drew for it.
type Asking = (u16, Vec<u8>);

/// The secure channel's opcodes a hostile device changes.
const PBKDF_PARAM_RESPONSE: u8 = 0x21;
const PASE_PAKE2: u8 = 0x23;
const CASE_SIGMA2: u8 = 0x31;
const STATUS_REPORT: u8 = 0x40;

impl<T> Saying<T> {
    /// How many tries the asker at `port` has made, now that it is `asking`:
    /// the same exchange said again is the same try.
    fn asked(&mut self, port: Option<u16>, asking: Asking) -> u32 {
        let asked = match self.askers.iter_mut().find(|asker| asker.port == port) {
            Some(asker) if asker.asking == asking => return asker.asked,
            Some(asker) => {
                asker.asked += 1;
                asker.asking = asking;
                asker.asked
            }
            None => {
                self.askers.push(Asker {
                    port,
                    asked: 1,
                    asking,
                });
                1
            }
        };
        println!("{}", serde_json::json!({ "asked": asked }));
        asked
    }

    /// `data`, as the device says it to `to`: `None` to say it unchanged. A
    /// message of an unsecured session has its session id, 0, at its second
    /// byte and its security flags, 0, at its fourth.
    fn changed(&mut self, data: &[u8], to: &Address) -> Option<Vec<u8>> {
        let &[flags, low, high, 0, ..] = data else {
            return None;
        };
        if (low, high) != (0, 0) {
            return None;
        }
        let source = if flags & 0x04 != 0 { 8 } else { 0 };
        let destination = match flags & 0x03 {
            1 => 8,
            2 => 2,
            _ => 0,
        };
        // Its counter, then the exchange's flags, opcode, id and protocol.
        let at = 8 + source + destination;
        let (exchange, opcode) = (*data.get(at)?, *data.get(at + 1)?);
        let id = u16::from_le_bytes([*data.get(at + 2)?, *data.get(at + 3)?]);
        let asking = (id, data.get(8 + source..at)?.to_vec());
        if data.get(at + 4..at + 6)? != [0, 0] {
            return None;
        }
        let payload = at + 6 + if exchange & 0x02 != 0 { 4 } else { 0 };
        let status = |said: &[u8]| {
            let mut report = data.get(..payload)?.to_vec();
            *report.get_mut(at + 1)? = STATUS_REPORT;
            report.extend(said);
            Some(report)
        };
        let port = match to {
            Address::Udp(at) | Address::Tcp(at) => Some(at.port()),
            _ => None,
        };
        if opcode == PBKDF_PARAM_RESPONSE {
            let asked = self.asked(port, asking);
            if asked <= self.busy {
                // Busy, of the secure channel: ask again in half a second.
                return status(&[8, 0, 0, 0, 0, 0, 4, 0, 0xF4, 0x01]);
            }
            return with_iterations(data, payload, self.iterations?);
        }
        let cut_short = |asker: &Asker| asker.port == port && asker.asked <= self.cuts_short;
        if opcode == PASE_PAKE2 && self.askers.iter().any(cut_short) {
            // A failure of the secure channel: a parameter that isn't valid.
            return status(&[1, 0, 0, 0, 0, 0, 2, 0]);
        }
        if opcode == CASE_SIGMA2 && self.disowns {
            // A failure of the secure channel: no shared trust roots.
            return status(&[1, 0, 0, 0, 0, 0, 1, 0]);
        }
        None
    }
}

/// `data`, a PBKDFParamResponse whose TLV starts at `payload`, with its
/// iteration count, the first member of its fourth, written over.
fn with_iterations(data: &[u8], payload: usize, iterations: u32) -> Option<Vec<u8>> {
    const PARAMS: [u8; 2] = [0x35, 0x04];
    let found = data
        .get(payload..)?
        .windows(3)
        .position(|at| at[..2] == PARAMS && matches!(at[2], 0x24..=0x26))?;
    let count = payload + found + PARAMS.len();
    // An unsigned integer of 1, 2 or 4 bytes, by its control byte.
    let width = 1 << (data.get(count)? - 0x24);
    let mut said = data.get(..count)?.to_vec();
    said.extend([0x26, *data.get(count + 1)?]);
    said.extend(iterations.to_le_bytes());
    said.extend(data.get(count + 2 + width..)?);
    Some(said)
}

impl<T: NetworkSend> NetworkSend for Saying<T> {
    async fn send_to(&mut self, data: &[u8], to: Address) -> Result<(), Error> {
        match self.changed(data, &to) {
            Some(said) => self.to.send_to(&said, to).await,
            None => self.to.send_to(data, to).await,
        }
    }
}

/// Resolves once the device is on the network.
async fn joined() {
    while !JOINED.load(Ordering::SeqCst) {
        Timer::after(Duration::from_millis(50)).await;
    }
}

/// The device's Wi-Fi or Thread radio: the one network it sees is whichever
/// it is told to join.
struct Wireless(NetworkType);

impl NetCtl for Wireless {
    fn net_type(&self) -> NetworkType {
        self.0
    }

    fn connect_max_time_seconds(&self) -> u8 {
        20
    }

    async fn scan<F>(&self, _network: Option<&[u8]>, _found: F) -> Result<(), NetCtlError>
    where
        F: FnMut(&NetworkScanInfo) -> Result<(), Error>,
    {
        Err(NetCtlError::Other(ErrorCode::InvalidAction.into()))
    }

    async fn connect(&self, creds: &WirelessCreds<'_>) -> Result<(), NetCtlError> {
        let given = match creds {
            WirelessCreds::Wifi { ssid, pass } => serde_json::json!({ "wifi": {
                "ssid": String::from_utf8_lossy(ssid),
                "password": String::from_utf8_lossy(pass),
            } }),
            WirelessCreds::Thread { dataset_tlv } => {
                let hex: String = dataset_tlv
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                let _ = DATASET.0.try_send(hex.clone());
                serde_json::json!({ "thread": hex })
            }
        };
        if JOINED.load(Ordering::SeqCst) {
            return Ok(());
        }
        println!("{given}");
        if UNWELCOME.load(Ordering::SeqCst) {
            return Err(NetCtlError::AuthFailure);
        }
        JOINED.store(true, Ordering::SeqCst);
        Ok(())
    }
}

impl NetChangeNotif for Wireless {
    async fn wait_changed(&self) {
        core::future::pending().await
    }
}

impl WirelessDiag for Wireless {
    fn connected(&self) -> Result<bool, Error> {
        Ok(JOINED.load(Ordering::SeqCst))
    }
}

impl WifiDiag for Wireless {}

impl ThreadDiag for Wireless {}

/// Where a device out of its box is found: `--bluetooth`.
enum Radio {
    /// This adapter, through BlueZ.
    Adapter(String),
    /// The test rig's stand-in (`jadpo_matter::Bluetooth::Rig`).
    Rig(Async<TcpListener>),
}

impl Radio {
    fn open(at: &str) -> Result<Radio, Error> {
        if at != "rig" {
            return Ok(Radio::Adapter(at.to_string()));
        }
        Ok(Radio::Rig(Async::<TcpListener>::bind(([127, 0, 0, 1], 0))?))
    }

    fn shown(&self) -> String {
        match self {
            Radio::Adapter(name) => name.clone(),
            Radio::Rig(listener) => listener
                .get_ref()
                .local_addr()
                .map(|at| at.to_string())
                .unwrap_or_default(),
        }
    }

    /// Advertises, and carries the messages of whoever connects.
    async fn run(&self, advertised: &AdvData, btp: &Btp) -> Result<(), Error> {
        match self {
            #[cfg(target_os = "linux")]
            Radio::Adapter(name) => {
                let failed = |error: zbus::Error| {
                    eprintln!("virtual_device: D-Bus: {error}");
                    Error::from(ErrorCode::StdIoError)
                };
                let bus = zbus::Connection::system().await.map_err(failed)?;
                let heard = async {
                    let _ = ADVERTISE.1.recv().await;
                    println!("{}", serde_json::json!({ "advertising": true }));
                    bluez::run_peripheral(&bus, Some(name), "Jadpo", advertised, btp).await
                };
                let quiet = async {
                    let _ = QUIET.1.recv().await;
                    Ok(())
                };
                // Dropped, it has BlueZ take back what it registered.
                futures_lite::future::or(heard, quiet).await?;
                println!("{}", serde_json::json!({ "quiet": true }));
                core::future::pending().await
            }
            #[cfg(not(target_os = "linux"))]
            Radio::Adapter(name) => {
                eprintln!("virtual_device: Bluetooth on {name} needs Linux");
                Err(ErrorCode::StdIoError.into())
            }
            Radio::Rig(listener) => loop {
                let (peer, _) = listener.accept().await?;
                // Whoever leaves early leaves room for the next.
                let _ = rig(&peer, advertised, btp).await;
            },
        }
    }
}

/// One connection of the test rig's Bluetooth, in the frames
/// `jadpo_matter`'s `bluetooth/rig.rs` describes.
async fn rig(peer: &Async<TcpStream>, advertised: &AdvData, btp: &Btp) -> Result<(), Error> {
    const MTU: Option<u16> = Some(247);
    let say = async |value: &[u8]| -> Result<(), Error> {
        let mut to = peer;
        to.write_all(&(value.len() as u16).to_be_bytes()).await?;
        to.write_all(value).await?;
        Ok(())
    };
    let payload: Vec<u8> = advertised.service_payload_iter().collect();
    say(&payload).await?;
    btp.reset();
    let listened = Cell::new(false);
    let hear = async {
        let mut from = peer;
        loop {
            let mut length = [0u8; 2];
            from.read_exact(&mut length).await?;
            let mut value = vec![0u8; usize::from(u16::from_be_bytes(length))];
            from.read_exact(&mut value).await?;
            if value.is_empty() {
                listened.set(true);
            } else {
                btp.process_incoming(MTU, BtAddr([0, 0, 0, 0, 0, 9]), &value)?;
            }
        }
    };
    let speak = async {
        let mut frame = [0u8; 512];
        loop {
            if LEAVES.load(Ordering::SeqCst) && JOINED.load(Ordering::SeqCst) {
                return Err(ErrorCode::NoNetworkInterface.into());
            }
            let length = if listened.get() {
                btp.process_outgoing(MTU, &mut frame)?
            } else {
                0
            };
            if length == 0 {
                Timer::after(Duration::from_millis(5)).await;
            } else {
                say(&frame[..length]).await?;
            }
        }
    };
    futures_lite::future::or(hear, speak).await
}

/// Prints the fabric table each time it changes.
async fn watch_fabrics(matter: &Matter<'_>) -> Result<(), Error> {
    let mut shown: Option<Vec<serde_json::Value>> = None;
    loop {
        let fabrics = matter.with_state(|state| {
            state
                .fabrics
                .iter()
                .map(|fabric| {
                    serde_json::json!({
                        "index": fabric.fab_idx().get(),
                        "fabric_id": format!("{:016X}", fabric.fabric_id()),
                        "node_id": format!("{:016X}", fabric.node_id()),
                        "instance": format!(
                            "{:016X}-{:016X}",
                            fabric.compressed_fabric_id(),
                            fabric.node_id()
                        ),
                        "vendor_id": fabric.vendor_id(),
                        "label": fabric.label(),
                    })
                })
                .collect::<Vec<_>>()
        });
        if shown.as_ref() != Some(&fabrics) {
            println!("{}", serde_json::json!({ "fabrics": fabrics }));
            shown = Some(fabrics);
        }
        Timer::after(Duration::from_millis(50)).await;
    }
}

/// Runs the program that has its Thread radio, given the port its Matter is
/// at, the dataset it was, and each of its services as one is added.
async fn on_thread(
    node: &dyn rs_matter::transport::TransportHost,
    port: u16,
    program: &Path,
    radio: &Path,
) -> Result<(), Error> {
    use std::io::Write as _;

    let dataset = DATASET.1.recv().await.unwrap_or_default();
    // It stops once its input ends, as this program does.
    let mut running = std::process::Command::new(program)
        .arg(radio)
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    let mut input = running.stdin.take().ok_or(ErrorCode::StdIoError)?;
    writeln!(input, "{port}\n{dataset}")?;
    let mut said = std::collections::HashSet::new();
    loop {
        let mut services = Vec::new();
        node.mdns_services(&mut |service| {
            services.push(service);
            Ok(())
        })?;
        for service in services {
            let mut buf = [0u8; 512];
            let (one, _) = service.service(node, &mut buf)?;
            if said.insert(one.name.to_string()) {
                let text: Vec<_> = one.txt_kvs.clone().collect();
                let subtypes: Vec<_> = one.service_subtypes.clone().collect();
                let service = serde_json::json!({
                    "instance": one.name,
                    "kind": format!("{}.{}", one.service, one.protocol),
                    "subtypes": subtypes,
                    "text": text,
                });
                writeln!(input, "{service}")?;
            }
        }
        Timer::after(Duration::from_millis(50)).await;
    }
}

/// The mDNS responder: the system's Bonjour on a Mac; on Linux rs-matter's
/// own, on the interface and socket the controller would choose
/// (`jadpo_matter::mdns`), so the two meet on the same interface, with
/// either family it has.
#[cfg(target_os = "macos")]
async fn run_mdns<C: Crypto>(
    matter: &Matter<'_>,
    _crypto: C,
    _discriminator: u16,
) -> Result<(), Error> {
    jadpo_matter::mdns::bonjour::run(matter, None).await
}

#[cfg(not(target_os = "macos"))]
async fn run_mdns<C: Crypto>(
    matter: &Matter<'_>,
    crypto: C,
    discriminator: u16,
) -> Result<(), Error> {
    let on = jadpo_matter::mdns::interfaces(None)
        .and_then(|found| {
            found
                .into_iter()
                .next()
                .ok_or_else(|| "no network interface".to_string())
        })
        .map_err(|problem| {
            eprintln!("virtual_device: mDNS: {problem}");
            ErrorCode::StdIoError
        })?;
    let socket = jadpo_matter::mdns::socket(&on).map_err(|error| {
        eprintln!("virtual_device: mDNS on {}: {error}", on.name);
        ErrorCode::StdIoError
    })?;
    let hostname = format!("JADPO{discriminator:07X}");
    jadpo_matter::mdns::respond(&socket, &on, &hostname, matter, crypto).await
}

/// An on/off switch: a light's, with the lighting feature, or a plug's.
struct Switch<const LIGHTING: bool> {
    on: Mutex<Cell<bool>>,
}

impl<const LIGHTING: bool> Switch<LIGHTING> {
    const fn new() -> Self {
        Switch {
            on: Mutex::new(Cell::new(false)),
        }
    }
}

const PLUG_ON_OFF: Cluster<'static> = on_off_cluster::FULL_CLUSTER
    .with_revision(6)
    .with_features(0)
    .with_attrs(with!(required; on_off_cluster::AttributeId::OnOff))
    .with_cmds(with!(
        on_off_cluster::CommandId::Off
            | on_off_cluster::CommandId::On
            | on_off_cluster::CommandId::Toggle
    ));

const LIGHT_ON_OFF: Cluster<'static> = on_off_cluster::FULL_CLUSTER
    .with_revision(6)
    .with_features(on_off_cluster::Feature::LIGHTING.bits())
    .with_attrs(with!(
        required;
        on_off_cluster::AttributeId::OnOff
            | on_off_cluster::AttributeId::GlobalSceneControl
            | on_off_cluster::AttributeId::OnTime
            | on_off_cluster::AttributeId::OffWaitTime
            | on_off_cluster::AttributeId::StartUpOnOff
    ))
    .with_cmds(with!(
        on_off_cluster::CommandId::Off
            | on_off_cluster::CommandId::On
            | on_off_cluster::CommandId::Toggle
            | on_off_cluster::CommandId::OffWithEffect
            | on_off_cluster::CommandId::OnWithRecallGlobalScene
            | on_off_cluster::CommandId::OnWithTimedOff
    ));

impl<const LIGHTING: bool> OnOffHooks for Switch<LIGHTING> {
    const CLUSTER: Cluster<'static> = if LIGHTING { LIGHT_ON_OFF } else { PLUG_ON_OFF };
    const PERSIST_DELAY_MS: u32 = 0;

    fn set_on_off(&self, on: bool) {
        self.on.lock(|state| state.set(on));
    }

    async fn handle_off_with_effect(&self, _effect: EffectVariantEnum) {}

    async fn run<F: Fn(on_off::OutOfBandMessage)>(&self, notify: F) {
        pressed(|on| {
            self.set_on_off(on);
            notify(on_off::OutOfBandMessage::Update(on));
        })
        .await
    }
}

/// Does `switch` each time the device's own switch is pressed.
async fn pressed(switch: impl Fn(bool)) {
    while let Ok(on) = PRESSED.1.recv().await {
        switch(on);
        println!("{}", serde_json::json!({ "on": on }));
    }
    core::future::pending::<()>().await
}

/// What a metering plug switches: a 1 kW heater, its energy counted from
/// when the device started.
struct Load {
    on: Mutex<Cell<bool>>,
    drawn: Mutex<Cell<Drawn>>,
}

/// What a load has drawn, in milliwatt-seconds, up to `at`, and when the
/// milliwatt-hours it makes last changed: a reading's own time, the same
/// however often it is read.
#[derive(Clone, Copy)]
struct Drawn {
    at: u64,
    mws: i64,
    read_at: u64,
}

const LOAD_MW: i64 = 1_000_000;
const MAINS_MV: i64 = 230_000;

impl Load {
    fn new() -> Self {
        let now = Instant::now().as_millis();
        Load {
            on: Mutex::new(Cell::new(false)),
            drawn: Mutex::new(Cell::new(Drawn {
                at: now,
                mws: 0,
                read_at: now,
            })),
        }
    }

    fn power_mw(&self) -> i64 {
        if self.on.lock(Cell::get) { LOAD_MW } else { 0 }
    }

    /// The energy drawn so far, in milliwatt-hours, and when it came to
    /// that.
    fn energy_mwh(&self) -> (i64, u64) {
        let power = self.power_mw();
        self.drawn.lock(|drawn| {
            let mut now = drawn.get();
            let before = now.mws / 3600;
            let at = Instant::now().as_millis();
            now.mws += power * (at.saturating_sub(now.at) as i64) / 1000;
            now.at = at;
            if now.mws / 3600 != before {
                now.read_at = at;
            }
            drawn.set(now);
            (now.mws / 3600, now.read_at)
        })
    }

    fn switch(&self, on: bool) {
        self.energy_mwh();
        self.on.lock(|state| state.set(on));
    }

    /// Does `sampled` each time what `read` measures has changed, looked at
    /// four times a second.
    async fn sample<T: PartialEq>(&self, read: impl Fn(&Load) -> T, sampled: impl Fn()) {
        let mut last = read(self);
        loop {
            Timer::after(Duration::from_millis(250)).await;
            let now = read(self);
            if now != last {
                last = now;
                sampled();
            }
        }
    }
}

struct MeteredSwitch<'a> {
    load: &'a Load,
}

impl OnOffHooks for MeteredSwitch<'_> {
    const CLUSTER: Cluster<'static> = PLUG_ON_OFF;
    const PERSIST_DELAY_MS: u32 = 0;

    fn set_on_off(&self, on: bool) {
        self.load.switch(on);
    }

    async fn handle_off_with_effect(&self, _effect: EffectVariantEnum) {}

    async fn run<F: Fn(on_off::OutOfBandMessage)>(&self, notify: F) {
        pressed(|on| {
            self.set_on_off(on);
            notify(on_off::OutOfBandMessage::Update(on));
        })
        .await
    }
}

macro_rules! accuracy {
    ($type:ident, $max:expr) => {
        MeasurementAccuracy::new(
            MeasurementTypeEnum::$type,
            0,
            $max,
            &[MeasurementAccuracyRange::percent(0, $max, 100)],
        )
    };
}

struct Meter<'a> {
    load: &'a Load,
}

impl ElecPwrMeasHooks for Meter<'_> {
    const CLUSTER: Cluster<'static> = elec_pwr_meas::FULL_CLUSTER
        .with_revision(3)
        .with_features(elec_pwr_meas::Feature::ALTERNATING_CURRENT.bits())
        .with_attrs(with!(
            required;
            elec_pwr_meas::AttributeId::Voltage | elec_pwr_meas::AttributeId::ActiveCurrent
        ))
        .with_cmds(with!())
        .with_events(with!());
    const POWER_MODE: PowerModeEnum = PowerModeEnum::AC;
    const ACCURACY: &'static [MeasurementAccuracy] = &[
        accuracy!(Voltage, 260_000),
        accuracy!(ActiveCurrent, 16_000),
        accuracy!(ActivePower, 3_680_000),
    ];

    fn active_power(&self) -> Option<i64> {
        Some(self.load.power_mw())
    }

    fn voltage(&self) -> Option<i64> {
        Some(MAINS_MV)
    }

    fn active_current(&self) -> Option<i64> {
        Some(self.load.power_mw() * 1000 / MAINS_MV)
    }

    async fn run<F: Fn(elec_pwr_meas::OutOfBandMessage)>(&self, notify: F) {
        self.load
            .sample(Load::power_mw, || {
                notify(elec_pwr_meas::OutOfBandMessage::Update)
            })
            .await
    }
}

struct EnergyMeter<'a> {
    load: &'a Load,
}

impl ElecEnergyMeasHooks for EnergyMeter<'_> {
    const CLUSTER: Cluster<'static> = elec_energy_meas::FULL_CLUSTER
        .with_revision(2)
        .with_features(
            elec_energy_meas::Feature::IMPORTED_ENERGY.bits()
                | elec_energy_meas::Feature::CUMULATIVE_ENERGY.bits(),
        )
        .with_attrs(with!(required; elec_energy_meas::AttributeId::CumulativeEnergyImported))
        .with_cmds(with!())
        .with_events(with!(elec_energy_meas::EventId::CumulativeEnergyMeasured));
    const ACCURACY: MeasurementAccuracy = accuracy!(ElectricalEnergy, 1_000_000_000);

    fn cumulative_energy_imported(&self) -> Option<EnergyMeasurement> {
        let (energy, read_at) = self.load.energy_mwh();
        Some(EnergyMeasurement::cumulative(
            energy,
            Timestamp::systime(read_at),
        ))
    }

    async fn run<F: Fn(elec_energy_meas::OutOfBandMessage)>(&self, notify: F) {
        self.load
            .sample(Load::energy_mwh, || {
                notify(elec_energy_meas::OutOfBandMessage::Update)
            })
            .await
    }
}

/// Reads its commands on stdin, a line each, until stdin closes.
fn listen(kind: Kind) {
    std::thread::spawn(move || {
        for line in std::io::stdin().lines() {
            let Ok(line) = line else { return };
            if !line.trim().is_empty() && obey(kind, &line).is_none() {
                eprintln!("virtual_device: no command `{line}`");
            }
        }
    });
}

/// Does the command `line`; `None` when it isn't one.
fn obey(kind: Kind, line: &str) -> Option<()> {
    let mut words = line.split_whitespace();
    let command = words.next()?;
    let value = words.next();
    let measured = |name: &str, value: i64, changed: (u16, u32, u32)| {
        println!("{}", serde_json::json!({ name: value }));
        let _ = TOLD
            .0
            .try_send(Told::Changed(changed.0, changed.1, changed.2));
    };
    match command {
        "lose" => {
            let count: u32 = value?.parse().ok()?;
            LOSE.store(count, Ordering::SeqCst);
            println!("{}", serde_json::json!({ "losing": count }));
        }
        "on" | "off" => {
            let _ = PRESSED.0.try_send(command == "on");
        }
        "advertise" => {
            let _ = ADVERTISE.0.try_send(());
        }
        "quiet" => {
            let _ = QUIET.0.try_send(());
        }
        "window" => {
            let _ = TOLD.0.try_send(Told::Window);
        }
        "temperature" => {
            let value: i16 = value?.parse().ok()?;
            TEMPERATURE.store(value, Ordering::SeqCst);
            let changed = match kind {
                Kind::Sensor => (
                    PART,
                    temperature_cluster::FULL_CLUSTER.id,
                    temperature_cluster::AttributeId::MeasuredValue as u32,
                ),
                _ => (
                    PART,
                    thermostat_cluster::FULL_CLUSTER.id,
                    thermostat_cluster::AttributeId::LocalTemperature as u32,
                ),
            };
            measured("temperature", i64::from(value), changed);
        }
        "humidity" => {
            let value: u16 = value?.parse().ok()?;
            HUMIDITY.store(value, Ordering::SeqCst);
            measured(
                "humidity",
                i64::from(value),
                (
                    SECOND_PART,
                    humidity_cluster::FULL_CLUSTER.id,
                    humidity_cluster::AttributeId::MeasuredValue as u32,
                ),
            );
        }
        "occupied" => {
            let value: u8 = value?.parse().ok().filter(|value| *value <= 1)?;
            OCCUPIED.store(value == 1, Ordering::SeqCst);
            measured(
                "occupied",
                i64::from(value),
                (
                    PART,
                    occupancy_cluster::FULL_CLUSTER.id,
                    occupancy_cluster::AttributeId::Occupancy as u32,
                ),
            );
        }
        "people" => {
            let mut people = Vec::new();
            for person in value.into_iter().chain(words) {
                let mut said = person.split(',').map(str::parse::<i16>);
                let (number, across, away) = (said.next()?, said.next()?, said.next()?);
                people.push((u8::try_from(number.ok()?).ok()?, across.ok()?, away.ok()?));
            }
            let _ = TOLD.0.try_send(Told::People(people));
        }
        "light" => {
            let value: i32 = value?.parse().ok()?;
            LIGHT.store(value, Ordering::SeqCst);
            measured(
                "light",
                i64::from(value),
                (
                    SECOND_PART,
                    light_cluster::FULL_CLUSTER.id,
                    light_cluster::AttributeId::MeasuredValue as u32,
                ),
            );
        }
        "battery" => {
            let value: u8 = value?.parse().ok()?;
            BATTERY.store(value, Ordering::SeqCst);
            measured(
                "battery",
                i64::from(value),
                (
                    PART,
                    power_source_cluster::FULL_CLUSTER.id,
                    power_source_cluster::AttributeId::BatPercentRemaining as u32,
                ),
            );
        }
        _ => return None,
    }
    Some(())
}

/// The device's handlers, the commands `lose <n>` names done and then held
/// unanswered for [`LOST_FOR`].
struct Losing<H>(H);

impl<H: Handles> Handles for Losing<H> {
    fn read(
        &self,
        ctx: impl ReadContext,
        reply: impl ReadReply,
    ) -> impl Future<Output = Result<(), Error>> {
        self.0.read(ctx, reply)
    }

    fn write(&self, ctx: impl WriteContext) -> impl Future<Output = Result<(), Error>> {
        self.0.write(ctx)
    }

    async fn invoke(&self, ctx: impl InvokeContext, reply: impl InvokeReply) -> Result<(), Error> {
        let losing = LOSE
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok();
        // As the devices in people's homes do, it says it is leaving a
        // fabric before it does.
        let leaving = ctx.cmd().cluster_id == credentials_cluster::FULL_CLUSTER.id
            && ctx.cmd().cmd_id == credentials_cluster::CommandId::RemoveFabric as u32;
        if leaving {
            let request = credentials_cluster::RemoveFabricRequest::new(ctx.data().clone());
            let index = request.fabric_index()?;
            ctx.emit_event(
                0,
                basic_cluster::FULL_CLUSTER.id,
                basic_cluster::EventId::Leave as u32,
                EventPriority::Critical,
                |mut tw| {
                    tw.start_struct(&EVENT_DATA_TAG)?;
                    tw.u8(&TLVTag::Context(0), index)?;
                    Ok(tw.end_container()?)
                },
            )?;
            Timer::after(SAYS_LEAVE_FOR).await;
        }
        let done = self.0.invoke(ctx, reply).await;
        if losing {
            Timer::after(LOST_FOR).await;
        }
        done
    }

    fn bump_dataver(&self, ctx: impl MatchContext) {
        self.0.bump_dataver(ctx)
    }

    fn lifecycle(&self, ctx: impl HandlerContext, op: LifecycleOp) -> Result<(), Error> {
        self.0.lifecycle(ctx, op)
    }

    fn run(&self, ctx: impl HandlerContext) -> impl Future<Output = Result<(), Error>> {
        self.0.run(ctx)
    }
}

/// A preset the thermostat has built in.
struct Preset {
    handle: &'static [u8],
    scenario: PresetScenarioEnum,
    name: &'static str,
    heating: i16,
    cooling: i16,
}

/// The thermostat's presets: home and away.
const PRESETS: [Preset; 2] = [
    Preset {
        handle: b"home",
        scenario: PresetScenarioEnum::Occupied,
        name: "Home",
        heating: 2100,
        cooling: 2500,
    },
    Preset {
        handle: b"away",
        scenario: PresetScenarioEnum::Unoccupied,
        name: "Away",
        heating: 1600,
        cooling: 2800,
    },
];

/// The thermostat as its endpoint lists it: [`Climate`]'s cluster with
/// presets, which rs-matter 0.5.1's handler refuses to be built with, so
/// [`Presetting`] serves them in front of it.
const CLIMATE_WITH_PRESETS: Cluster<'static> = thermostat_cluster::FULL_CLUSTER
    .with_revision(11)
    .with_features(
        thermostat_cluster::Feature::HEATING.bits()
            | thermostat_cluster::Feature::COOLING.bits()
            | thermostat_cluster::Feature::PRESETS.bits(),
    )
    .with_attrs(with!(
        required;
        thermostat_cluster::AttributeId::AbsMinHeatSetpointLimit
            | thermostat_cluster::AttributeId::AbsMaxHeatSetpointLimit
            | thermostat_cluster::AttributeId::AbsMinCoolSetpointLimit
            | thermostat_cluster::AttributeId::AbsMaxCoolSetpointLimit
            | thermostat_cluster::AttributeId::OccupiedHeatingSetpoint
            | thermostat_cluster::AttributeId::OccupiedCoolingSetpoint
            | thermostat_cluster::AttributeId::MinHeatSetpointLimit
            | thermostat_cluster::AttributeId::MaxHeatSetpointLimit
            | thermostat_cluster::AttributeId::MinCoolSetpointLimit
            | thermostat_cluster::AttributeId::MaxCoolSetpointLimit
            | thermostat_cluster::AttributeId::ThermostatRunningState
            | thermostat_cluster::AttributeId::PresetTypes
            | thermostat_cluster::AttributeId::NumberOfPresets
            | thermostat_cluster::AttributeId::ActivePresetHandle
            | thermostat_cluster::AttributeId::Presets
    ))
    .with_cmds(with!(
        thermostat_cluster::CommandId::SetpointRaiseLower
            | thermostat_cluster::CommandId::SetActivePresetRequest
    ))
    .with_events(with!());

/// A thermostat with [`PRESETS`]: their attributes and
/// `SetActivePresetRequest` served here, everything else by rs-matter's
/// handler. Choosing a preset takes its setpoints.
struct Presetting<'a, H: ThermostatHooks> {
    thermostat: &'a thermostat::ThermostatHandler<H>,
    inner: AsyncHandler<thermostat::HandlerAdaptor<&'a thermostat::ThermostatHandler<H>>>,
    active: Mutex<Cell<Option<usize>>>,
}

impl<'a, H: ThermostatHooks> Presetting<'a, H> {
    fn new(thermostat: &'a thermostat::ThermostatHandler<H>) -> Self {
        Presetting {
            thermostat,
            inner: AsyncHandler(thermostat::HandlerAdaptor(thermostat)),
            active: Mutex::new(Cell::new(None)),
        }
    }

    fn presets(attr: u32) -> bool {
        use thermostat_cluster::AttributeId;
        [
            AttributeId::PresetTypes,
            AttributeId::NumberOfPresets,
            AttributeId::ActivePresetHandle,
            AttributeId::Presets,
        ]
        .iter()
        .any(|id| *id as u32 == attr)
    }

    /// One of the preset attributes, the item `index` names of a list.
    fn read_presets(
        &self,
        attr: u32,
        index: Option<Nullable<u16>>,
        mut reply: impl Reply,
    ) -> Result<(), Error> {
        use thermostat_cluster::AttributeId;
        let tag = reply.tag().clone();
        let mut w = reply.writer();
        if attr == AttributeId::NumberOfPresets as u32 {
            w.u8(&tag, PRESETS.len() as u8)?;
        } else if attr == AttributeId::ActivePresetHandle as u32 {
            match self.active.lock(Cell::get).and_then(|at| PRESETS.get(at)) {
                Some(preset) => w.str(&tag, preset.handle)?,
                None => w.null(&tag)?,
            }
        } else if attr == AttributeId::PresetTypes as u32 {
            // One type a scenario, one preset each, named.
            listed(&mut w, &tag, index, PRESETS.len(), |w, tag, at| {
                w.start_struct(tag)?;
                w.u8(&TLVTag::Context(0), PRESETS[at].scenario as u8)?;
                w.u8(&TLVTag::Context(1), 1)?;
                w.u16(
                    &TLVTag::Context(2),
                    thermostat_cluster::PresetTypeFeaturesBitmap::SUPPORTS_NAMES.bits(),
                )?;
                Ok(w.end_container()?)
            })?;
        } else {
            let len = match (&index, ENDLESS.load(Ordering::SeqCst)) {
                (Some(_), true) => usize::MAX,
                // Asked for whole, it doesn't fit, so its items are asked
                // for one by one.
                (None, true) => return Err(ErrorCode::NoSpace.into()),
                (_, false) => PRESETS.len(),
            };
            listed(&mut w, &tag, index, len, |w, tag, at| {
                let preset = &PRESETS[at % PRESETS.len()];
                w.start_struct(tag)?;
                w.str(&TLVTag::Context(0), preset.handle)?;
                w.u8(&TLVTag::Context(1), preset.scenario as u8)?;
                w.utf8(&TLVTag::Context(2), preset.name)?;
                w.i16(&TLVTag::Context(3), preset.cooling)?;
                w.i16(&TLVTag::Context(4), preset.heating)?;
                w.bool(&TLVTag::Context(5), true)?;
                Ok(w.end_container()?)
            })?;
        }
        drop(w);
        reply.complete()
    }
}

/// A list attribute of `len` items, written by `item`: the whole list, an
/// empty one, or the one item `index` names, as rs-matter reads a list too
/// long for one message.
fn listed<W: TLVWrite>(
    w: &mut W,
    tag: &TLVTag,
    index: Option<Nullable<u16>>,
    len: usize,
    item: impl Fn(&mut W, &TLVTag, usize) -> Result<(), Error>,
) -> Result<(), Error> {
    match index.map(Nullable::into_option) {
        None => {
            w.start_array(tag)?;
            for at in 0..len {
                item(w, &TLVTag::Anonymous, at)?;
            }
            w.end_container()?;
        }
        Some(None) => {
            w.start_array(tag)?;
            w.end_container()?;
        }
        Some(Some(at)) if usize::from(at) < len => item(w, tag, usize::from(at))?,
        Some(Some(_)) => return Err(ErrorCode::ConstraintError.into()),
    }
    Ok(())
}

impl<H: ThermostatHooks> Handles for Presetting<'_, H> {
    async fn read(&self, ctx: impl ReadContext, reply: impl ReadReply) -> Result<(), Error> {
        let attr = ctx.attr().attr_id;
        if !Self::presets(attr) {
            return self.inner.read(ctx, reply).await;
        }
        let index = ctx.attr().list_index.clone();
        match reply.with_dataver(self.thermostat.dataver())? {
            Some(reply) => self.read_presets(attr, index, reply),
            None => Ok(()),
        }
    }

    fn write(&self, ctx: impl WriteContext) -> impl Future<Output = Result<(), Error>> {
        self.inner.write(ctx)
    }

    async fn invoke(&self, ctx: impl InvokeContext, reply: impl InvokeReply) -> Result<(), Error> {
        let cmd = ctx.cmd();
        if cmd.cmd_id != thermostat_cluster::CommandId::SetActivePresetRequest as u32 {
            return self.inner.invoke(ctx, reply).await;
        }
        let (endpoint, cluster) = (cmd.endpoint_id, cmd.cluster_id);
        let request = thermostat_cluster::SetActivePresetRequestRequest::new(ctx.data().clone());
        let chosen = match request.preset_handle()?.into_option() {
            None => None,
            Some(handle) => Some(
                PRESETS
                    .iter()
                    .position(|preset| preset.handle == handle.0)
                    .ok_or(ErrorCode::ConstraintError)?,
            ),
        };
        self.active.lock(|active| active.set(chosen));
        if let Some(preset) = chosen.and_then(|at| PRESETS.get(at)) {
            self.thermostat
                .out_of_band_message(OutOfBandMessage::OccupiedHeatingSetpoint(preset.heating));
            self.thermostat
                .out_of_band_message(OutOfBandMessage::OccupiedCoolingSetpoint(preset.cooling));
        }
        ctx.notify_attr_changed(
            endpoint,
            cluster,
            thermostat_cluster::AttributeId::ActivePresetHandle as u32,
        );
        Ok(())
    }

    fn bump_dataver(&self, ctx: impl MatchContext) {
        self.inner.bump_dataver(ctx)
    }

    fn lifecycle(&self, ctx: impl HandlerContext, op: LifecycleOp) -> Result<(), Error> {
        self.inner.lifecycle(ctx, op)
    }

    fn run(&self, ctx: impl HandlerContext) -> impl Future<Output = Result<(), Error>> {
        self.inner.run(ctx)
    }
}

/// The room a thermostat or a valve is in: 18 °C until it is told another
/// temperature.
struct Room {
    heating: Mutex<Cell<bool>>,
}

impl Room {
    fn new() -> Self {
        Room {
            heating: Mutex::new(Cell::new(false)),
        }
    }

    fn apply(&self, mode: SystemModeEnum, heating_setpoint: i16) {
        let warm = TEMPERATURE.load(Ordering::SeqCst);
        let heating =
            matches!(mode, SystemModeEnum::Heat | SystemModeEnum::Auto) && warm < heating_setpoint;
        self.heating.lock(|state| state.set(heating));
    }

    fn running(&self) -> RelayStateBitmap {
        if self.heating.lock(Cell::get) {
            RelayStateBitmap::HEAT
        } else {
            RelayStateBitmap::empty()
        }
    }
}

/// A thermostat that heats and cools, on mains.
struct Climate<'a> {
    room: &'a Room,
}

impl ThermostatHooks for Climate<'_> {
    const CLUSTER: Cluster<'static> = thermostat_cluster::FULL_CLUSTER
        .with_revision(11)
        .with_features(
            thermostat_cluster::Feature::HEATING.bits()
                | thermostat_cluster::Feature::COOLING.bits(),
        )
        .with_attrs(with!(
            required;
            thermostat_cluster::AttributeId::AbsMinHeatSetpointLimit
                | thermostat_cluster::AttributeId::AbsMaxHeatSetpointLimit
                | thermostat_cluster::AttributeId::AbsMinCoolSetpointLimit
                | thermostat_cluster::AttributeId::AbsMaxCoolSetpointLimit
                | thermostat_cluster::AttributeId::OccupiedHeatingSetpoint
                | thermostat_cluster::AttributeId::OccupiedCoolingSetpoint
                | thermostat_cluster::AttributeId::MinHeatSetpointLimit
                | thermostat_cluster::AttributeId::MaxHeatSetpointLimit
                | thermostat_cluster::AttributeId::MinCoolSetpointLimit
                | thermostat_cluster::AttributeId::MaxCoolSetpointLimit
                | thermostat_cluster::AttributeId::ThermostatRunningState
        ))
        .with_cmds(with!(thermostat_cluster::CommandId::SetpointRaiseLower))
        .with_events(with!());
    const CONTROL_SEQUENCE_OF_OPERATION: ControlSequenceOfOperationEnum =
        ControlSequenceOfOperationEnum::CoolingAndHeating;
    const OCCUPIED_HEATING_SETPOINT: i16 = 2000;
    const OCCUPIED_COOLING_SETPOINT: i16 = 2600;
    const PERSIST_DELAY_MS: u32 = 0;

    fn local_temperature(&self) -> Option<i16> {
        Some(TEMPERATURE.load(Ordering::SeqCst))
    }

    fn running_state(&self) -> RelayStateBitmap {
        self.room.running()
    }

    fn apply(&self, system_mode: SystemModeEnum, heating_setpoint: i16, _cooling_setpoint: i16) {
        self.room.apply(system_mode, heating_setpoint);
    }

    async fn run<F: Fn(OutOfBandMessage)>(&self, _notify: F) {
        core::future::pending::<()>().await
    }
}

/// A radiator valve: a thermostat that only heats.
struct Valve<'a> {
    room: &'a Room,
}

impl ThermostatHooks for Valve<'_> {
    const CLUSTER: Cluster<'static> = thermostat_cluster::FULL_CLUSTER
        .with_revision(11)
        .with_features(thermostat_cluster::Feature::HEATING.bits())
        .with_attrs(with!(
            required;
            thermostat_cluster::AttributeId::AbsMinHeatSetpointLimit
                | thermostat_cluster::AttributeId::AbsMaxHeatSetpointLimit
                | thermostat_cluster::AttributeId::OccupiedHeatingSetpoint
                | thermostat_cluster::AttributeId::MinHeatSetpointLimit
                | thermostat_cluster::AttributeId::MaxHeatSetpointLimit
                | thermostat_cluster::AttributeId::ThermostatRunningState
        ))
        .with_cmds(with!(thermostat_cluster::CommandId::SetpointRaiseLower))
        .with_events(with!());
    const CONTROL_SEQUENCE_OF_OPERATION: ControlSequenceOfOperationEnum =
        ControlSequenceOfOperationEnum::HeatingOnly;
    const OCCUPIED_HEATING_SETPOINT: i16 = 2000;
    const PERSIST_DELAY_MS: u32 = 0;

    fn local_temperature(&self) -> Option<i16> {
        Some(TEMPERATURE.load(Ordering::SeqCst))
    }

    fn running_state(&self) -> RelayStateBitmap {
        self.room.running()
    }

    fn apply(&self, system_mode: SystemModeEnum, heating_setpoint: i16, _cooling_setpoint: i16) {
        self.room.apply(system_mode, heating_setpoint);
    }

    async fn run<F: Fn(OutOfBandMessage)>(&self, _notify: F) {
        core::future::pending::<()>().await
    }
}

/// The valve's own controls: its child lock (`keypad_lockout`), and the
/// unit it shows, both writable.
struct Controls {
    dataver: Dataver,
    lockout: Mutex<Cell<KeypadLockoutEnum>>,
    display: Mutex<Cell<TemperatureDisplayModeEnum>>,
}

impl Controls {
    fn new(dataver: Dataver) -> Self {
        Controls {
            dataver,
            lockout: Mutex::new(Cell::new(KeypadLockoutEnum::NoLockout)),
            display: Mutex::new(Cell::new(TemperatureDisplayModeEnum::Celsius)),
        }
    }
}

impl controls_cluster::ClusterHandler for Controls {
    const CLUSTER: Cluster<'static> = controls_cluster::FULL_CLUSTER
        .with_revision(2)
        .with_attrs(with!(
            required;
            controls_cluster::AttributeId::TemperatureDisplayMode
                | controls_cluster::AttributeId::KeypadLockout
        ))
        .with_cmds(with!())
        .with_events(with!());

    fn dataver(&self) -> u32 {
        self.dataver.get()
    }

    fn dataver_changed(&self) {
        self.dataver.changed();
    }

    fn temperature_display_mode(
        &self,
        _ctx: impl ReadContext,
    ) -> Result<TemperatureDisplayModeEnum, Error> {
        Ok(self.display.lock(Cell::get))
    }

    fn keypad_lockout(&self, _ctx: impl ReadContext) -> Result<KeypadLockoutEnum, Error> {
        Ok(self.lockout.lock(Cell::get))
    }

    fn set_temperature_display_mode(
        &self,
        ctx: impl WriteContext,
        value: TemperatureDisplayModeEnum,
    ) -> Result<(), Error> {
        self.display.lock(|display| display.set(value));
        ctx.notify_changed();
        Ok(())
    }

    fn set_keypad_lockout(
        &self,
        ctx: impl WriteContext,
        value: KeypadLockoutEnum,
    ) -> Result<(), Error> {
        self.lockout.lock(|lockout| lockout.set(value));
        ctx.notify_changed();
        Ok(())
    }
}

/// The valve's battery: two AA cells, 80% full until it is told another
/// charge.
struct Battery {
    dataver: Dataver,
}

impl power_source_cluster::ClusterHandler for Battery {
    const CLUSTER: Cluster<'static> = power_source_cluster::FULL_CLUSTER
        .with_revision(3)
        .with_features(
            power_source_cluster::Feature::BATTERY.bits()
                | power_source_cluster::Feature::REPLACEABLE.bits(),
        )
        .with_attrs(with!(
            required;
            power_source_cluster::AttributeId::BatPercentRemaining
                | power_source_cluster::AttributeId::BatChargeLevel
                | power_source_cluster::AttributeId::BatReplacementNeeded
                | power_source_cluster::AttributeId::BatReplaceability
                | power_source_cluster::AttributeId::BatReplacementDescription
                | power_source_cluster::AttributeId::BatQuantity
        ))
        .with_cmds(with!())
        .with_events(with!());

    fn dataver(&self) -> u32 {
        self.dataver.get()
    }

    fn dataver_changed(&self) {
        self.dataver.changed();
    }

    fn status(&self, _ctx: impl ReadContext) -> Result<PowerSourceStatusEnum, Error> {
        Ok(PowerSourceStatusEnum::Active)
    }

    fn order(&self, _ctx: impl ReadContext) -> Result<u8, Error> {
        Ok(0)
    }

    fn description<P: TLVBuilderParent>(
        &self,
        _ctx: impl ReadContext,
        out: Utf8StrBuilder<P>,
    ) -> Result<P, Error> {
        Ok(out.set("Battery")?)
    }

    fn bat_percent_remaining(&self, _ctx: impl ReadContext) -> Result<Nullable<u8>, Error> {
        Ok(Nullable::some(BATTERY.load(Ordering::SeqCst)))
    }

    fn bat_charge_level(&self, _ctx: impl ReadContext) -> Result<BatChargeLevelEnum, Error> {
        Ok(BatChargeLevelEnum::OK)
    }

    fn bat_replacement_needed(&self, _ctx: impl ReadContext) -> Result<bool, Error> {
        Ok(false)
    }

    fn bat_replaceability(&self, _ctx: impl ReadContext) -> Result<BatReplaceabilityEnum, Error> {
        Ok(BatReplaceabilityEnum::UserReplaceable)
    }

    fn bat_replacement_description<P: TLVBuilderParent>(
        &self,
        _ctx: impl ReadContext,
        out: Utf8StrBuilder<P>,
    ) -> Result<P, Error> {
        Ok(out.set("2 x AA")?)
    }

    fn bat_quantity(&self, _ctx: impl ReadContext) -> Result<u8, Error> {
        Ok(2)
    }

    fn endpoint_list<P: TLVBuilderParent>(
        &self,
        _ctx: impl ReadContext,
        builder: rs_matter::dm::ArrayAttributeRead<
            rs_matter::tlv::ToTLVArrayBuilder<P, rs_matter::im::EndptId>,
            rs_matter::tlv::ToTLVBuilder<P, rs_matter::im::EndptId>,
        >,
    ) -> Result<P, Error> {
        match builder {
            rs_matter::dm::ArrayAttributeRead::ReadAll(builder) => {
                Ok(builder.push(&PART)?.end()?)
            }
            rs_matter::dm::ArrayAttributeRead::ReadOne(0, builder) => Ok(builder.set(&PART)?),
            rs_matter::dm::ArrayAttributeRead::ReadOne(_, _) => {
                Err(ErrorCode::ConstraintError.into())
            }
            rs_matter::dm::ArrayAttributeRead::ReadNone(builder) => Ok(builder.end()?),
        }
    }
}

/// A sensor's thermometer: 21.5 °C until it is told another temperature.
struct Thermometer {
    dataver: Dataver,
}

impl temperature_cluster::ClusterHandler for Thermometer {
    const CLUSTER: Cluster<'static> = temperature_cluster::FULL_CLUSTER
        .with_revision(4)
        .with_attrs(with!(required))
        .with_cmds(with!())
        .with_events(with!());

    fn dataver(&self) -> u32 {
        self.dataver.get()
    }

    fn dataver_changed(&self) {
        self.dataver.changed();
    }

    fn measured_value(&self, _ctx: impl ReadContext) -> Result<Nullable<i16>, Error> {
        Ok(Nullable::some(TEMPERATURE.load(Ordering::SeqCst)))
    }

    fn min_measured_value(&self, _ctx: impl ReadContext) -> Result<Nullable<i16>, Error> {
        Ok(Nullable::some(-2000))
    }

    fn max_measured_value(&self, _ctx: impl ReadContext) -> Result<Nullable<i16>, Error> {
        Ok(Nullable::some(6000))
    }
}

/// A sensor's hygrometer: 45% relative humidity until it is told another.
struct Hygrometer {
    dataver: Dataver,
}

impl humidity_cluster::ClusterHandler for Hygrometer {
    const CLUSTER: Cluster<'static> = humidity_cluster::FULL_CLUSTER
        .with_revision(3)
        .with_attrs(with!(required))
        .with_cmds(with!())
        .with_events(with!());

    fn dataver(&self) -> u32 {
        self.dataver.get()
    }

    fn dataver_changed(&self) {
        self.dataver.changed();
    }

    fn measured_value(&self, _ctx: impl ReadContext) -> Result<Nullable<u16>, Error> {
        Ok(Nullable::some(HUMIDITY.load(Ordering::SeqCst)))
    }

    fn min_measured_value(&self, _ctx: impl ReadContext) -> Result<Nullable<u16>, Error> {
        Ok(Nullable::some(0))
    }

    fn max_measured_value(&self, _ctx: impl ReadContext) -> Result<Nullable<u16>, Error> {
        Ok(Nullable::some(10000))
    }
}

/// How many seconds a presence sensor goes on saying someone is there once
/// it finds no one, until it is written, and the least and most it takes.
const HOLD_TIME: u16 = 10;
const HOLD_TIMES: std::ops::RangeInclusive<u16> = 10..=300;

/// A presence sensor's sensitivity until it is written, counted from 0, and
/// how many levels it has.
const SENSITIVITY: u8 = 1;
const SENSITIVITIES: u8 = 3;

/// A presence sensor's radar: no one there until it is told.
struct Presence {
    dataver: Dataver,
    hold_time: AtomicU16,
}

impl occupancy_cluster::ClusterHandler for Presence {
    const CLUSTER: Cluster<'static> = occupancy_cluster::FULL_CLUSTER
        .with_revision(5)
        .with_features(occupancy_cluster::Feature::RADAR.bits())
        .with_attrs(with!(
            required;
            occupancy_cluster::AttributeId::HoldTime
                | occupancy_cluster::AttributeId::HoldTimeLimits
        ))
        .with_cmds(with!())
        .with_events(with!());

    fn dataver(&self) -> u32 {
        self.dataver.get()
    }

    fn dataver_changed(&self) {
        self.dataver.changed();
    }

    fn occupancy(&self, _ctx: impl ReadContext) -> Result<OccupancyBitmap, Error> {
        Ok(if OCCUPIED.load(Ordering::SeqCst) {
            OccupancyBitmap::OCCUPIED
        } else {
            OccupancyBitmap::empty()
        })
    }

    fn occupancy_sensor_type(
        &self,
        _ctx: impl ReadContext,
    ) -> Result<OccupancySensorTypeEnum, Error> {
        Ok(OccupancySensorTypeEnum::PIR)
    }

    fn occupancy_sensor_type_bitmap(
        &self,
        _ctx: impl ReadContext,
    ) -> Result<OccupancySensorTypeBitmap, Error> {
        Ok(OccupancySensorTypeBitmap::PIR)
    }

    fn hold_time(&self, _ctx: impl ReadContext) -> Result<u16, Error> {
        Ok(self.hold_time.load(Ordering::SeqCst))
    }

    fn hold_time_limits<P: TLVBuilderParent>(
        &self,
        _ctx: impl ReadContext,
        out: occupancy_cluster::HoldTimeLimitsStructBuilder<P>,
    ) -> Result<P, Error> {
        out.hold_time_min(*HOLD_TIMES.start())?
            .hold_time_max(*HOLD_TIMES.end())?
            .hold_time_default(HOLD_TIME)?
            .end()
    }

    fn set_hold_time(&self, ctx: impl WriteContext, value: u16) -> Result<(), Error> {
        if !HOLD_TIMES.contains(&value) {
            return Err(ErrorCode::ConstraintError.into());
        }
        self.hold_time.store(value, Ordering::SeqCst);
        ctx.notify_changed();
        Ok(())
    }
}

/// A presence sensor's sensitivity, writable.
struct Sensitivity {
    dataver: Dataver,
    level: AtomicU8,
}

impl sensitivity_cluster::ClusterHandler for Sensitivity {
    const CLUSTER: Cluster<'static> = sensitivity_cluster::FULL_CLUSTER
        .with_revision(1)
        .with_features(sensitivity_cluster::Feature::SENSITIVITY_LEVEL.bits())
        .with_attrs(with!(
            required;
            sensitivity_cluster::AttributeId::CurrentSensitivityLevel
                | sensitivity_cluster::AttributeId::SupportedSensitivityLevels
                | sensitivity_cluster::AttributeId::DefaultSensitivityLevel
        ))
        .with_cmds(with!())
        .with_events(with!());

    fn dataver(&self) -> u32 {
        self.dataver.get()
    }

    fn dataver_changed(&self) {
        self.dataver.changed();
    }

    fn current_sensitivity_level(&self, _ctx: impl ReadContext) -> Result<u8, Error> {
        Ok(self.level.load(Ordering::SeqCst))
    }

    fn supported_sensitivity_levels(&self, _ctx: impl ReadContext) -> Result<u8, Error> {
        Ok(SENSITIVITIES)
    }

    fn default_sensitivity_level(&self, _ctx: impl ReadContext) -> Result<u8, Error> {
        Ok(SENSITIVITY)
    }

    fn set_current_sensitivity_level(
        &self,
        ctx: impl WriteContext,
        value: u8,
    ) -> Result<(), Error> {
        if value >= SENSITIVITIES {
            return Err(ErrorCode::ConstraintError.into());
        }
        self.level.store(value, Ordering::SeqCst);
        ctx.notify_changed();
        Ok(())
    }

    fn handle_suppress_alarm(
        &self,
        _ctx: impl InvokeContext,
        _request: sensitivity_cluster::SuppressAlarmRequest<'_>,
    ) -> Result<(), Error> {
        Err(ErrorCode::CommandNotFound.into())
    }

    fn handle_enable_disable_alarm(
        &self,
        _ctx: impl InvokeContext,
        _request: sensitivity_cluster::EnableDisableAlarmRequest<'_>,
    ) -> Result<(), Error> {
        Err(ErrorCode::CommandNotFound.into())
    }
}

/// A presence sensor's way of saying where people are: Aqara's
/// OccupantLocation cluster, of which it has the command that asks for them
/// and the event that lists them.
const LOCATOR: Cluster<'static> = Cluster {
    id: 0x115F_FC0C,
    revision: 1,
    feature_map: 0,
    attributes: attributes!(),
    commands: commands!(Command::new(SUBSCRIBE_LOCATION, None, Access::WO)),
    events: events!(Event::new(LOCATED, Access::RV)),
    with_attrs: with!(all),
    with_cmds: with!(all),
    with_events: with!(all),
};
const SUBSCRIBE_LOCATION: u32 = 0;
const LOCATED: u32 = 0;

/// Whether it has been asked where people are.
static ASKED: AtomicBool = AtomicBool::new(false);

struct Locator {
    dataver: Dataver,
}

impl rs_matter::dm::Handler for Locator {
    fn read(&self, ctx: impl ReadContext, reply: impl ReadReply) -> Result<(), Error> {
        let Some(writer) = reply.with_dataver(self.dataver.get())? else {
            return Ok(());
        };
        let attribute = ctx.attr();
        if attribute.is_system() {
            LOCATOR.read(attribute, writer)
        } else {
            Err(ErrorCode::AttributeNotFound.into())
        }
    }

    fn invoke(&self, ctx: impl InvokeContext, _reply: impl InvokeReply) -> Result<(), Error> {
        if ctx.cmd().cmd_id != SUBSCRIBE_LOCATION {
            return Err(ErrorCode::CommandNotFound.into());
        }
        let seconds = ctx.data().structure()?.ctx(0)?.u16()?;
        if seconds > 3_600 {
            return Err(ErrorCode::ConstraintError.into());
        }
        ASKED.store(seconds > 0, Ordering::SeqCst);
        println!("{}", serde_json::json!({ "locating": seconds }));
        Ok(())
    }

    fn bump_dataver(&self, ctx: impl MatchContext) {
        if ctx.cluster().is_none_or(|cluster| cluster == LOCATOR.id) {
            self.dataver.changed();
        }
    }
}

impl NonBlockingHandler for Locator {}

/// The event's fields: its list of people, each with what else the cluster
/// says of them.
fn located(mut tw: impl TLVWrite, people: &[(u8, i16, i16)]) -> Result<(), Error> {
    tw.start_struct(&EVENT_DATA_TAG)?;
    tw.start_array(&TLVTag::Context(0))?;
    for (number, across, away) in people {
        tw.start_struct(&TLVTag::Anonymous)?;
        tw.u8(&TLVTag::Context(0), *number)?;
        tw.i16(&TLVTag::Context(1), *across)?;
        tw.i16(&TLVTag::Context(2), *away)?;
        tw.u16(&TLVTag::Context(3), 0)?;
        tw.u8(&TLVTag::Context(4), 1)?;
        tw.bool(&TLVTag::Context(5), false)?;
        tw.u8(&TLVTag::Context(6), 0)?;
        tw.u8(&TLVTag::Context(7), 255)?;
        tw.end_container()?;
    }
    tw.end_container()?;
    Ok(tw.end_container()?)
}

/// A presence sensor's light meter.
struct LightMeter {
    dataver: Dataver,
}

impl light_cluster::ClusterHandler for LightMeter {
    const CLUSTER: Cluster<'static> = light_cluster::FULL_CLUSTER
        .with_revision(3)
        .with_attrs(with!(required))
        .with_cmds(with!())
        .with_events(with!());

    fn dataver(&self) -> u32 {
        self.dataver.get()
    }

    fn dataver_changed(&self) {
        self.dataver.changed();
    }

    fn measured_value(&self, _ctx: impl ReadContext) -> Result<Nullable<u16>, Error> {
        Ok(u16::try_from(LIGHT.load(Ordering::SeqCst))
            .map_or_else(|_| Nullable::none(), Nullable::some))
    }

    fn min_measured_value(&self, _ctx: impl ReadContext) -> Result<Nullable<u16>, Error> {
        Ok(Nullable::some(1))
    }

    fn max_measured_value(&self, _ctx: impl ReadContext) -> Result<Nullable<u16>, Error> {
        Ok(Nullable::some(40_001))
    }
}

#[allow(dead_code)]
fn _rng(_: Rng) {}
