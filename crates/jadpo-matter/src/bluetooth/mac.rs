//! Bluetooth on a Mac: CoreBluetooth, through `btleplug`, which needs a
//! Tokio runtime. It runs on a thread of its own, asked over channels, so
//! the controller's own thread waits for nothing of it.
//!
//! macOS asks its user before a program may use Bluetooth, for the
//! terminal it was started from, and ends a program that uses it where no
//! one can be asked. So Bluetooth is only touched once the terminal has
//! been allowed it ([`allowed`]); until then the reason says how.
//!
//! Matter's own service is macOS's to use unless Apple's developer profile
//! is installed. Nothing says whether it is: without it the service is
//! left out of what a device offers, or writing to it is refused, so
//! either is told with [`super::HINT`].

use std::time::Duration;

use btleplug::api::{
    Central as _, CentralEvent, CentralState, Characteristic, Manager as _, Peripheral as _,
    ScanFilter, ValueNotification, WriteType,
};
use btleplug::platform::{Adapter, Manager, Peripheral, PeripheralId};
use corebluetooth::{CBManagerAuthorization, CentralManager};
use futures_lite::{Stream, StreamExt as _};
use rs_matter::transport::network::BtAddr;
use rs_matter::transport::network::btp::{
    AdvData, Btp, C1_CHARACTERISTIC_UUID, C2_CHARACTERISTIC_UUID, MATTER_BLE_SERVICE_UUID,
};
use rs_matter::transport::network::mdns::CommissionableFilter;

use super::{FRAME_MAX, Link, carry, within};

/// How long Bluetooth has to say that it is on.
const OPEN: Duration = Duration::from_secs(8);

/// How long connecting to a device and finding its service may take.
const CONNECT: Duration = Duration::from_secs(20);

/// How long the device has to take one write.
const WRITE: Duration = Duration::from_secs(10);

/// The devices one pairing remembers finding.
const KNOWN: usize = 64;

/// What the controller asks of the thread.
enum Ask {
    /// The next device matching a filter that isn't among those tried.
    Next {
        filter: CommissionableFilter,
        tried: Vec<PeripheralId>,
        found: async_channel::Sender<Result<PeripheralId, String>>,
    },
    /// A connection to a device: its MTU once it is open, then what is
    /// written each way until either end is dropped.
    Talk {
        device: PeripheralId,
        opened: async_channel::Sender<Result<Option<u16>, String>>,
        writes: async_channel::Receiver<Write>,
        values: async_channel::Sender<Vec<u8>>,
    },
}

enum Write {
    Value(Vec<u8>, async_channel::Sender<Result<(), String>>),
    Subscribe(async_channel::Sender<Result<(), String>>),
}

/// The thread, and the devices it found by the addresses the controller
/// knows them by: CoreBluetooth gives a device an id of its own and never
/// its address.
pub(super) struct Machine {
    asks: async_channel::Sender<Ask>,
    known: std::cell::RefCell<Vec<PeripheralId>>,
}

/// Whether the terminal, or the app, that Jadpo runs in may use Bluetooth.
/// Reading this asks no one.
fn allowed() -> Result<(), String> {
    match CentralManager::authorization() {
        CBManagerAuthorization::AllowedAlways => Ok(()),
        CBManagerAuthorization::Restricted => {
            Err("this Mac's settings don't let apps use Bluetooth".to_string())
        }
        _ => Err(
            "the terminal Jadpo runs in isn't allowed Bluetooth: add it in System Settings, under Privacy & Security, Bluetooth, and start it again"
                .to_string(),
        ),
    }
}

impl Machine {
    pub(super) async fn open(_joins: bool) -> Result<Machine, String> {
        allowed()?;
        let (asks, asked) = async_channel::bounded(1);
        let (ready, opened) = async_channel::bounded(1);
        std::thread::Builder::new()
            .name("jadpo-bluetooth".to_string())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build();
                match runtime {
                    Ok(runtime) => runtime.block_on(serve(asked, ready)),
                    Err(error) => {
                        let _ = ready.try_send(Err(error.to_string()));
                    }
                }
            })
            .map_err(|error| format!("Bluetooth's thread didn't start: {error}"))?;
        within(OPEN, "this Mac's Bluetooth didn't answer", async {
            opened.recv().await.unwrap_or_else(|_| Err(stopped()))
        })
        .await?;
        Ok(Machine {
            asks,
            known: std::cell::RefCell::default(),
        })
    }

    /// The address the controller knows the `at`th device found by.
    fn address(at: usize) -> BtAddr {
        BtAddr([0, 0, 0, 0, 0, u8::try_from(at + 1).unwrap_or(u8::MAX)])
    }

    fn found_as(&self, device: BtAddr) -> Option<PeripheralId> {
        let at = usize::from(*device.0.last()?).checked_sub(1)?;
        self.known.borrow().get(at).cloned()
    }

    pub(super) async fn next(
        &self,
        filter: &CommissionableFilter,
        tried: &[BtAddr],
    ) -> Result<BtAddr, String> {
        if self.known.borrow().len() >= KNOWN {
            return Err("too many devices nearby claim the code's discriminator".to_string());
        }
        let (found, answer) = async_channel::bounded(1);
        let ask = Ask::Next {
            filter: filter.clone(),
            tried: tried
                .iter()
                .filter_map(|device| self.found_as(*device))
                .collect(),
            found,
        };
        self.asks.send(ask).await.map_err(|_| stopped())?;
        let device = answer.recv().await.map_err(|_| stopped())??;
        let mut known = self.known.borrow_mut();
        let at = match known.iter().position(|known| *known == device) {
            Some(at) => at,
            None => {
                known.push(device);
                known.len() - 1
            }
        };
        Ok(Machine::address(at))
    }

    pub(super) async fn talk(&self, device: BtAddr, btp: &Btp) -> Result<(), String> {
        let id = self
            .found_as(device)
            .ok_or_else(|| "the device wasn't found by this scan".to_string())?;
        let (opened, open) = async_channel::bounded(1);
        let (writing, writes) = async_channel::bounded(1);
        // More than the device may send unanswered, so none is dropped.
        let (values, read) = async_channel::bounded(256);
        let ask = Ask::Talk {
            device: id,
            opened,
            writes,
            values,
        };
        self.asks.send(ask).await.map_err(|_| stopped())?;
        let mtu = open.recv().await.map_err(|_| stopped())??;
        let link = Connected { mtu, writing };
        let mut said = std::pin::pin!(read.map(Ok));
        carry(btp, device, &link, &mut said).await
    }

    /// The thread stops scanning, and lets go of its device, as the ask it
    /// answers is dropped; what it does next waits until it has.
    pub(super) async fn rest(&self, _talked: Option<BtAddr>) {}
}

fn stopped() -> String {
    "Bluetooth's thread stopped".to_string()
}

/// The controller's end of a connection the thread holds.
struct Connected {
    mtu: Option<u16>,
    writing: async_channel::Sender<Write>,
}

impl Connected {
    async fn ask(
        &self,
        write: impl FnOnce(async_channel::Sender<Result<(), String>>) -> Write,
    ) -> Result<(), String> {
        let (done, answer) = async_channel::bounded(1);
        self.writing.send(write(done)).await.map_err(|_| closed())?;
        answer.recv().await.map_err(|_| closed())?
    }
}

impl Link for Connected {
    fn mtu(&self) -> Option<u16> {
        self.mtu
    }

    async fn write(&self, value: &[u8]) -> Result<(), String> {
        self.ask(|done| Write::Value(value.to_vec(), done)).await
    }

    async fn subscribe(&self) -> Result<(), String> {
        self.ask(Write::Subscribe).await
    }
}

fn closed() -> String {
    "the device closed its Bluetooth connection".to_string()
}

// ---------------------------------------------------------------------------
// The thread.

/// Answers what is asked, one thing at a time, until no one can ask.
async fn serve(
    asked: async_channel::Receiver<Ask>,
    ready: async_channel::Sender<Result<(), String>>,
) {
    let adapter = match adapter().await {
        Ok(adapter) => {
            let _ = ready.try_send(Ok(()));
            adapter
        }
        Err(why) => {
            let _ = ready.try_send(Err(why));
            return;
        }
    };
    while let Ok(ask) = asked.recv().await {
        match ask {
            Ask::Next {
                filter,
                tried,
                found,
            } => {
                let next = tokio::select! {
                    next = scan(&adapter, &filter, &tried) => next,
                    () = found.closed() => Err(stopped()),
                };
                let _ = adapter.stop_scan().await;
                let _ = found.try_send(next);
            }
            Ask::Talk {
                device,
                opened,
                writes,
                values,
            } => {
                let Ok(device) = adapter.peripheral(&device).await else {
                    let _ = opened.try_send(Err("the device has gone".to_string()));
                    continue;
                };
                tokio::select! {
                    () = talk(&device, opened, writes, &values) => {}
                    () = values.closed() => {}
                    () = gone(&adapter, &device) => {}
                }
                let _ = tokio::time::timeout(WRITE, device.disconnect()).await;
            }
        }
    }
}

/// The Mac's adapter, once it is on.
async fn adapter() -> Result<Adapter, String> {
    let manager = Manager::new().await.map_err(|error| error.to_string())?;
    let adapter = manager
        .adapters()
        .await
        .map_err(|error| error.to_string())?
        .into_iter()
        .next()
        .ok_or_else(|| "this Mac has no Bluetooth".to_string())?;
    match adapter.adapter_state().await {
        Ok(CentralState::PoweredOn) => Ok(adapter),
        Ok(CentralState::PoweredOff) => Err("this Mac's Bluetooth is off".to_string()),
        _ => Err("this Mac's Bluetooth isn't ready".to_string()),
    }
}

/// The next device advertising Matter's service with what `filter` names.
async fn scan(
    adapter: &Adapter,
    filter: &CommissionableFilter,
    tried: &[PeripheralId],
) -> Result<PeripheralId, String> {
    let scanning = |error: btleplug::Error| format!("this Mac didn't scan for devices: {error}");
    let mut events = adapter.events().await.map_err(scanning)?;
    // Unfiltered: Matter's advertisement carries its service's data, and
    // doesn't list the service, which is what a filter looks at.
    adapter
        .start_scan(ScanFilter::default())
        .await
        .map_err(scanning)?;
    while let Some(event) = events.next().await {
        match event {
            CentralEvent::ServiceDataAdvertisement { id, service_data } => {
                let matches = service_data
                    .iter()
                    .find(|(service, _)| service.as_u128() == MATTER_BLE_SERVICE_UUID)
                    .and_then(|(_, data)| AdvData::parse_service_data(data))
                    .is_some_and(|said| said.matches(filter));
                if matches && !tried.contains(&id) {
                    return Ok(id);
                }
            }
            CentralEvent::StateUpdate(CentralState::PoweredOff) => {
                return Err("this Mac's Bluetooth was turned off".to_string());
            }
            _ => {}
        }
    }
    Err(stopped())
}

/// Connects to `device`, then writes what comes on `writes` and passes on
/// what it says, until the connection or either channel ends.
async fn talk(
    device: &Peripheral,
    opened: async_channel::Sender<Result<Option<u16>, String>>,
    writes: async_channel::Receiver<Write>,
    values: &async_channel::Sender<Vec<u8>>,
) {
    let connected = match tokio::time::timeout(CONNECT, connect(device)).await {
        Ok(connected) => connected,
        Err(_) => Err("the device didn't answer over Bluetooth".to_string()),
    };
    let (to, from, mut said) = match connected {
        Ok(connected) => connected,
        Err(why) => {
            let _ = opened.try_send(Err(why));
            return;
        }
    };
    let _ = opened.try_send(Ok(Some(device.mtu())));
    loop {
        tokio::select! {
            write = writes.recv() => match write {
                Ok(Write::Value(value, done)) => {
                    let sent = device.write(&to, &value, WriteType::WithResponse);
                    let _ = done.try_send(took(tokio::time::timeout(WRITE, sent).await));
                }
                Ok(Write::Subscribe(done)) => {
                    let sent = device.subscribe(&from);
                    let _ = done.try_send(took(tokio::time::timeout(WRITE, sent).await));
                }
                Err(_) => return,
            },
            value = said.next() => match value {
                Some(value) if value.uuid == from.uuid => {
                    // Longer than Bluetooth carries is passed on cut, which
                    // the reader refuses by its length.
                    let mut value = value.value;
                    value.truncate(FRAME_MAX);
                    if values.try_send(value).is_err() {
                        return;
                    }
                }
                Some(_) => {}
                None => return,
            },
        }
    }
}

/// Resolves once `device` has disconnected, which ends nothing by itself.
async fn gone(adapter: &Adapter, device: &Peripheral) {
    let Ok(mut events) = adapter.events().await else {
        return std::future::pending().await;
    };
    while let Some(event) = events.next().await {
        if matches!(event, CentralEvent::DeviceDisconnected(id) if id == device.id()) {
            return;
        }
    }
}

type Said = std::pin::Pin<Box<dyn Stream<Item = ValueNotification> + Send>>;

/// `device`'s two characteristics of Matter's service, and what it says.
async fn connect(device: &Peripheral) -> Result<(Characteristic, Characteristic, Said), String> {
    let connecting =
        |error: btleplug::Error| format!("the Bluetooth connection to the device failed: {error}");
    device.connect().await.map_err(connecting)?;
    device.discover_services().await.map_err(connecting)?;
    let find = |uuid: u128| {
        device.characteristics().into_iter().find(|found| {
            found.service_uuid.as_u128() == MATTER_BLE_SERVICE_UUID && found.uuid.as_u128() == uuid
        })
    };
    let (Some(to), Some(from)) = (find(C1_CHARACTERISTIC_UUID), find(C2_CHARACTERISTIC_UUID))
    else {
        return Err("macOS shows no Matter service on the device".to_string());
    };
    let said = device.notifications().await.map_err(connecting)?;
    Ok((to, from, said))
}

/// How a write went, macOS's own words kept: they say when it doesn't let
/// a program use Matter's service.
fn took(
    written: Result<Result<(), btleplug::Error>, tokio::time::error::Elapsed>,
) -> Result<(), String> {
    match written {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(format!("macOS didn't write to the device: {error}")),
        Err(_) => Err("the device stopped answering over Bluetooth".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use btleplug::api::bleuuid::uuid_from_u16;

    use super::*;

    fn machine(known: Vec<PeripheralId>) -> Machine {
        Machine {
            asks: async_channel::bounded(1).0,
            known: std::cell::RefCell::new(known),
        }
    }

    #[test]
    fn a_device_is_known_by_an_address_of_the_controllers_own() {
        let ids: Vec<PeripheralId> = (1..=3)
            .map(|at| PeripheralId::from(uuid_from_u16(at)))
            .collect();
        let machine = machine(ids.clone());
        for (at, id) in ids.iter().enumerate() {
            assert_eq!(machine.found_as(Machine::address(at)).as_ref(), Some(id));
        }
        assert_eq!(machine.found_as(Machine::address(3)), None);
        assert_eq!(machine.found_as(BtAddr([0; 6])), None);
    }

    #[test]
    fn a_thread_that_has_gone_says_so() {
        futures_lite::future::block_on(async {
            let machine = machine(vec![PeripheralId::from(uuid_from_u16(1))]);
            let filter = CommissionableFilter::default();
            assert_eq!(machine.next(&filter, &[]).await, Err(stopped()));
            assert_eq!(
                machine.talk(Machine::address(0), &Btp::new()).await,
                Err(stopped())
            );
        });
    }
}
