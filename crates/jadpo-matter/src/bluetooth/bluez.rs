//! Bluetooth on Linux: BlueZ, over the system's D-Bus. The scan is
//! rs-matter's ([`bluez::scan`]), and so is each interface of BlueZ's; this
//! picks the adapter, says why there is none to use, and holds the
//! connection.
//!
//! rs-matter has a central too, `bluez::run_central`, and it isn't used: it
//! reads what the device says from `zbus`'s cache of the property BlueZ
//! puts it in, which keeps the last value alone, so two that come while the
//! controller is busy are one, and the session ends for a message missed.
//! Here each of BlueZ's signals is read ([`Connected`]). It also waits for
//! the device's services without a limit, and never disconnects.

use std::collections::HashMap;
use std::time::Duration;

use futures_lite::{StreamExt as _, stream};
use rs_matter::error::ErrorCode;
use rs_matter::transport::network::BtAddr;
use rs_matter::transport::network::btp::{
    Btp, C1_CHARACTERISTIC_UUID, C2_CHARACTERISTIC_UUID, MATTER_BLE_SERVICE_UUID, bluez,
};
use rs_matter::transport::network::mdns::CommissionableFilter;
use rs_matter::utils::timers::Timer;
use rs_matter::utils::zbus_proxies::bluez::adapter::AdapterProxy;
use rs_matter::utils::zbus_proxies::bluez::device::DeviceProxy;
use rs_matter::utils::zbus_proxies::bluez::gatt_characteristic::GattCharacteristicProxy;
use zbus::fdo::{ManagedObjects, ObjectManagerProxy};
use zbus::zvariant::{ObjectPath, OwnedValue, Value};
use zbus::{Connection, MatchRule, MessageStream};

use super::{Link, carry, within};

/// How long BlueZ has to say what adapters there are, and to turn one on.
const OPEN: Duration = Duration::from_secs(8);

/// How long one scan runs before it starts again: BlueZ listens for ten
/// seconds, then rests for five unless it is asked afresh.
const SCAN_SECS: u16 = 10;

/// How long BlueZ has to answer anything: connecting to a device is the
/// longest.
const ANSWER: Duration = Duration::from_secs(25);

/// How long connecting to a device, and reading what it offers, may take.
const CONNECT: Duration = Duration::from_secs(20);

/// How often a connection is asked for, and how long is left between: one
/// asked for as a scan ends is often refused.
const CONNECT_TRIES: u32 = 4;
const CONNECT_AGAIN_MS: u64 = 500;

/// How long a device BlueZ says has disconnected is given to be connected
/// after all.
const GONE_MS: u64 = 500;

const SERVICE: &str = "org.bluez";

/// One adapter, by BlueZ's name for it, such as `hci0`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Adapter {
    name: String,
    powered: bool,
}

/// BlueZ, and the adapter one pairing uses. Its connection to D-Bus is its
/// own, so a scan it leaves running ends with it.
pub(super) struct Machine {
    bus: Connection,
    adapter: String,
}

impl Machine {
    /// The adapter to use; one that is off is turned on for a connection
    /// that `joins` devices to a network, and left alone for one that
    /// doesn't.
    pub(super) async fn open(joins: bool) -> Result<Machine, String> {
        within(OPEN, "BlueZ didn't answer", async {
            let bus = zbus::connection::Builder::system()
                .map(|builder| builder.method_timeout(ANSWER))
                .map_err(|_| no_bus())?
                .build()
                .await
                .map_err(|_| no_bus())?;
            let objects = ObjectManagerProxy::new(&bus, SERVICE, "/")
                .await
                .map_err(|error| refused(&error))?
                .get_managed_objects()
                .await
                .map_err(|error| refused(&error.into()))?;
            let adapters = objects
                .iter()
                .filter_map(|(path, interfaces)| {
                    let adapter = interfaces.get("org.bluez.Adapter1")?;
                    Some(Adapter {
                        name: path.as_str().rsplit('/').next()?.to_string(),
                        powered: powered(adapter),
                    })
                })
                .collect();
            let adapter = chosen(adapters)
                .ok_or_else(|| "this machine has no Bluetooth adapter".to_string())?;
            let machine = Machine {
                bus,
                adapter: adapter.name,
            };
            if !adapter.powered {
                let name = &machine.adapter;
                if !joins {
                    return Err(format!("the Bluetooth adapter {name} is off"));
                }
                machine
                    .adapter()
                    .await?
                    .set_powered(true)
                    .await
                    .map_err(|_| {
                        format!("the Bluetooth adapter {name} is off and BlueZ didn't turn it on, as when `rfkill` blocks it")
                    })?;
            }
            machine.forget(&objects).await;
            Ok(machine)
        })
        .await
    }

    /// Has BlueZ forget the new Matter devices it remembers, which a scan
    /// would find at once though they may be long gone: what is found from
    /// here on is heard now. One it is connected to, or that a person has
    /// paired with this machine, is left alone.
    async fn forget(&self, objects: &ManagedObjects) {
        let Ok(adapter) = self.adapter().await else {
            return;
        };
        let on = format!("/org/bluez/{}/", self.adapter);
        for (path, interfaces) in objects {
            if path.as_str().starts_with(&on)
                && interfaces.get("org.bluez.Device1").is_some_and(remembered)
            {
                let _ = adapter.remove_device(path).await;
            }
        }
    }

    async fn adapter(&self) -> Result<AdapterProxy<'_>, String> {
        AdapterProxy::new(&self.bus, format!("/org/bluez/{}", self.adapter))
            .await
            .map_err(|error| refused(&error))
    }

    /// The next device matching `filter` that isn't among `tried`, however
    /// long it takes.
    pub(super) async fn next(
        &self,
        filter: &CommissionableFilter,
        tried: &[BtAddr],
    ) -> Result<BtAddr, String> {
        loop {
            let began = std::time::Instant::now();
            let found = bluez::scan(
                &self.bus,
                Some(&self.adapter),
                filter,
                Some(SCAN_SECS),
                |device, _| (!tried.contains(&device)).then_some(device),
            )
            .await;
            match found {
                Ok(device) => return Ok(device),
                // Its time was up; an adapter that has gone ends the same
                // way, at once.
                Err(error)
                    if error.code() == ErrorCode::NoNetworkInterface
                        && began.elapsed() >= Duration::from_secs(u64::from(SCAN_SECS)) => {}
                Err(error) if error.code() == ErrorCode::NoNetworkInterface => {
                    return Err(format!("the Bluetooth adapter {} has gone", self.adapter));
                }
                Err(_) => return Err("BlueZ refused to scan".to_string()),
            }
        }
    }

    async fn device(&self, device: BtAddr) -> Result<DeviceProxy<'_>, zbus::Error> {
        DeviceProxy::builder(&self.bus)
            .destination(SERVICE)?
            .path(path(&self.adapter, device))?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
    }

    /// Connects to `device` and carries `btp`'s messages until the
    /// connection ends.
    pub(super) async fn talk(&self, device: BtAddr, btp: &Btp) -> Result<(), String> {
        let (link, said, standing) = within(
            CONNECT,
            "the device didn't answer over Bluetooth",
            self.connect(device),
        )
        .await?;
        let gone = stream::once_future(link.gone(standing));
        let said = said.filter_map(|change| value(&change.ok()?).map(Ok));
        let mut said = std::pin::pin!(stream::or(said, gone));
        carry(btp, device, &link, &mut said).await
    }

    /// A connection to `device`, then the changes of C2, its value among
    /// them, and the device's own, such as its disconnecting.
    async fn connect(
        &self,
        device: BtAddr,
    ) -> Result<(Connected<'_>, MessageStream, MessageStream), String> {
        let failed = |_: zbus::Error| "the Bluetooth connection to the device failed".to_string();
        let proxy = self.device(device).await.map_err(failed)?;
        let mut tries = 1;
        while let Err(error) = proxy.connect().await {
            if tries >= CONNECT_TRIES {
                return Err(failed(error));
            }
            tries += 1;
            Timer::after_millis(CONNECT_AGAIN_MS).await;
        }
        while !proxy.services_resolved().await.map_err(failed)? {
            Timer::after_millis(100).await;
        }
        let on = path(&self.adapter, device);
        let objects = ObjectManagerProxy::new(&self.bus, SERVICE, "/")
            .await
            .map_err(failed)?
            .get_managed_objects()
            .await
            .map_err(|error| failed(error.into()))?;
        let offered: Vec<Offered> = objects
            .iter()
            .filter_map(|(path, interfaces)| {
                let interface = ["org.bluez.GattService1", "org.bluez.GattCharacteristic1"]
                    .iter()
                    .find_map(|name| interfaces.get(*name))?;
                Some(Offered {
                    path: path.as_str().to_string(),
                    uuid: String::try_from(interface.get("UUID")?.clone()).ok()?,
                })
            })
            .collect();
        let (to, from) = characteristics(&on, &offered)
            .ok_or_else(|| "the device shows no Matter service".to_string())?;
        let to = GattCharacteristicProxy::builder(&self.bus)
            .destination(SERVICE)
            .and_then(|builder| builder.path(to.to_string()))
            .map_err(failed)?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .map_err(failed)?;
        let said = self.changes(from).await.map_err(failed)?;
        let standing = self.changes(&on).await.map_err(failed)?;
        let from = GattCharacteristicProxy::builder(&self.bus)
            .destination(SERVICE)
            .and_then(|builder| builder.path(from.to_string()))
            .map_err(failed)?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .map_err(failed)?;
        let link = Connected {
            // Older BlueZ doesn't say, and the least is used.
            mtu: to.mtu().await.ok().filter(|mtu| *mtu > 0),
            device: proxy,
            to,
            from,
        };
        Ok((link, said, standing))
    }

    /// Each change of a property of BlueZ's object `at`, none left out:
    /// what isn't read yet waits.
    async fn changes(&self, at: &str) -> Result<MessageStream, zbus::Error> {
        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(SERVICE)?
            .interface("org.freedesktop.DBus.Properties")?
            .member("PropertiesChanged")?
            .path(at.to_string())?
            .build();
        MessageStream::for_match_rule(rule, &self.bus, None).await
    }

    /// Stops scanning, and lets go of the device it `talked` to: BlueZ
    /// would keep one it has connected to for good, among the machine's
    /// own.
    pub(super) async fn rest(&self, talked: Option<BtAddr>) {
        match talked {
            None => {
                if let Ok(adapter) = self.adapter().await {
                    let _ = adapter.stop_discovery().await;
                }
            }
            Some(talked) => {
                if let Ok(device) = self.device(talked).await {
                    let _ = device.disconnect().await;
                }
                if let (Ok(adapter), Ok(path)) = (
                    self.adapter().await,
                    ObjectPath::try_from(path(&self.adapter, talked)),
                ) {
                    let _ = adapter.remove_device(&path).await;
                }
            }
        }
    }
}

/// A connection to a device, its Matter service's characteristics known.
struct Connected<'a> {
    mtu: Option<u16>,
    device: DeviceProxy<'a>,
    /// C1, which the device reads.
    to: GattCharacteristicProxy<'a>,
    /// C2, which it writes.
    from: GattCharacteristicProxy<'a>,
}

impl Connected<'_> {
    /// Resolves, with why the connection ended, once the device has
    /// disconnected; BlueZ may say so for a moment of one that hasn't.
    async fn gone(&self, mut standing: MessageStream) -> Result<Vec<u8>, String> {
        while let Some(change) = standing.next().await {
            let said = change.ok().and_then(|change| changed(&change, "Connected"));
            if said.and_then(|said| bool::try_from(said).ok()) != Some(false) {
                continue;
            }
            Timer::after_millis(GONE_MS).await;
            if !self.device.connected().await.unwrap_or(false) {
                break;
            }
        }
        Err("the device closed its Bluetooth connection".to_string())
    }
}

/// What BlueZ's signal `change` says `property` is now, if it does.
fn changed(change: &zbus::Message, property: &str) -> Option<OwnedValue> {
    let body = change.body();
    let (_, mut now, _): (String, HashMap<String, OwnedValue>, Vec<String>) =
        body.deserialize().ok()?;
    now.remove(property)
}

/// The value a characteristic's signal carries.
fn value(change: &zbus::Message) -> Option<Vec<u8>> {
    changed(change, "Value").and_then(|value| Vec::try_from(value).ok())
}

impl Link for Connected<'_> {
    fn mtu(&self) -> Option<u16> {
        self.mtu
    }

    async fn write(&self, value: &[u8]) -> Result<(), String> {
        // Answered by the device, as Matter asks, which paces them too.
        let kind = Value::from("request");
        self.to
            .write_value(value, HashMap::from([("type", &kind)]))
            .await
            .map_err(|_| "the device didn't take a message over Bluetooth".to_string())
    }

    async fn subscribe(&self) -> Result<(), String> {
        self.from
            .start_notify()
            .await
            .map_err(|_| "the device didn't let itself be listened to over Bluetooth".to_string())
    }
}

fn no_bus() -> String {
    "the system's D-Bus, which BlueZ is asked through, doesn't answer".to_string()
}

/// Why BlueZ didn't answer.
fn refused(error: &zbus::Error) -> String {
    let named = match error {
        zbus::Error::MethodError(name, _, _) => name.as_str().to_string(),
        zbus::Error::FDO(error) => match **error {
            zbus::fdo::Error::AccessDenied(_) => ACCESS_DENIED.to_string(),
            _ => String::new(),
        },
        _ => String::new(),
    };
    if named == ACCESS_DENIED {
        "the user running Jadpo may not use BlueZ; some systems keep it for the `bluetooth` group"
            .to_string()
    } else {
        "BlueZ, Linux's Bluetooth service, isn't running".to_string()
    }
}

const ACCESS_DENIED: &str = "org.freedesktop.DBus.Error.AccessDenied";

fn powered(adapter: &HashMap<String, OwnedValue>) -> bool {
    flag(adapter, "Powered")
}

fn flag(properties: &HashMap<String, OwnedValue>, name: &str) -> bool {
    properties
        .get(name)
        .and_then(|value| bool::try_from(value).ok())
        .unwrap_or(false)
}

/// Whether BlueZ's `device` is a new Matter device it only remembers: one
/// that has advertised Matter's service, and that nothing uses.
fn remembered(device: &HashMap<String, OwnedValue>) -> bool {
    let advertised = device
        .get("ServiceData")
        .and_then(|data| HashMap::<String, OwnedValue>::try_from(data.clone()).ok())
        .is_some_and(|data| {
            data.keys()
                .any(|service| number(service) == Some(MATTER_BLE_SERVICE_UUID))
        });
    advertised
        && !["Connected", "Paired", "Bonded", "Trusted"]
            .iter()
            .any(|used| flag(device, used))
}

/// The adapter used of several: the first that is on, else the first, in
/// the order of their numbers, so it is the same each time.
fn chosen(mut adapters: Vec<Adapter>) -> Option<Adapter> {
    adapters.sort_by_key(|adapter| (!adapter.powered, adapter.name.len(), adapter.name.clone()));
    adapters.into_iter().next()
}

/// One of BlueZ's services or characteristics.
struct Offered {
    path: String,
    uuid: String,
}

/// The paths of C1 and C2 of the Matter service of the device at `device`.
fn characteristics<'a>(device: &str, offered: &'a [Offered]) -> Option<(&'a str, &'a str)> {
    let within = |parent: &str, uuid: u128| {
        offered
            .iter()
            .find(|found| {
                found
                    .path
                    .strip_prefix(parent)
                    .is_some_and(|rest| rest.starts_with('/'))
                    && number(&found.uuid) == Some(uuid)
            })
            .map(|found| found.path.as_str())
    };
    let service = within(device, MATTER_BLE_SERVICE_UUID)?;
    Some((
        within(service, C1_CHARACTERISTIC_UUID)?,
        within(service, C2_CHARACTERISTIC_UUID)?,
    ))
}

/// The number a UUID written out is.
fn number(uuid: &str) -> Option<u128> {
    u128::from_str_radix(&uuid.replace('-', ""), 16).ok()
}

/// BlueZ's path for `device` on `adapter`.
fn path(adapter: &str, device: BtAddr) -> String {
    let address = device.0.map(|byte| format!("{byte:02X}")).join("_");
    format!("/org/bluez/{adapter}/dev_{address}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(name: &str, powered: bool) -> Adapter {
        Adapter {
            name: name.to_string(),
            powered,
        }
    }

    #[test]
    fn the_first_adapter_that_is_on_is_used() {
        assert_eq!(chosen(Vec::new()), None);
        assert_eq!(
            chosen(vec![
                adapter("hci10", true),
                adapter("hci2", true),
                adapter("hci0", false),
            ]),
            Some(adapter("hci2", true))
        );
        assert_eq!(
            chosen(vec![adapter("hci1", false), adapter("hci0", false)]),
            Some(adapter("hci0", false))
        );
    }

    #[test]
    fn a_devices_own_matter_service_is_used() {
        let offered = |path: &str, uuid: &str| Offered {
            path: path.to_string(),
            uuid: uuid.to_string(),
        };
        let matter = "0000fff6-0000-1000-8000-00805f9b34fb";
        let c1 = "18ee2ef5-263d-4559-959f-4f9c429f9d11";
        let c2 = "18EE2EF5-263D-4559-959F-4F9C429F9D12";
        let one = "/org/bluez/hci0/dev_02_00_00_00_00_01";
        let all = [
            // Another device's, whose path starts the same.
            offered(&format!("{one}0/service0001"), matter),
            offered(&format!("{one}0/service0001/char0002"), c1),
            // Another service with C1's number.
            offered(&format!("{one}/service0001"), "1801"),
            offered(&format!("{one}/service0001/char0002"), c1),
            offered(&format!("{one}/service000a"), matter),
            offered(&format!("{one}/service000a/char000b"), c1),
            offered(&format!("{one}/service000a/char000d"), c2),
        ];
        assert_eq!(
            characteristics(one, &all),
            Some((
                format!("{one}/service000a/char000b").as_str(),
                format!("{one}/service000a/char000d").as_str()
            ))
        );
        assert_eq!(characteristics(one, &all[..6]), None);
        assert_eq!(characteristics("/org/bluez/hci0/dev_X", &all), None);
    }

    /// A person's own devices stay theirs, and one in use stays so.
    #[test]
    fn only_a_matter_device_nothing_uses_is_forgotten() {
        let value = |value: Value<'_>| value.try_to_owned().expect("a value");
        let device = |service: &str, used: &[&str]| {
            let data = HashMap::from([(service.to_string(), value(Value::from(vec![0u8; 8])))]);
            let mut said = HashMap::from([("ServiceData".to_string(), value(data.into()))]);
            for name in ["Connected", "Paired", "Bonded", "Trusted"] {
                said.insert(name.to_string(), value(used.contains(&name).into()));
            }
            said
        };
        let matter = "0000fff6-0000-1000-8000-00805f9b34fb";
        assert!(remembered(&device(matter, &[])));
        for used in ["Connected", "Paired", "Bonded", "Trusted"] {
            assert!(!remembered(&device(matter, &[used])), "{used}");
        }
        assert!(!remembered(&device(
            "0000180f-0000-1000-8000-00805f9b34fb",
            &[]
        )));
        assert!(!remembered(&HashMap::new()));
    }

    #[test]
    fn a_devices_path_is_bluezs() {
        assert_eq!(
            path("hci0", BtAddr([0x02, 0, 0, 0xAB, 0, 0x01])),
            "/org/bluez/hci0/dev_02_00_00_AB_00_01"
        );
    }
}
