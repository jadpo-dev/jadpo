//! Pairing a device out of its box (area 11, "Pairing a new device";
//! chunks MT8 and MT9): opening its session over Bluetooth
//! ([`crate::bluetooth`]), and giving it the network it needs, the one
//! `wifi:` or `thread:` names, once its attestation has passed and it holds
//! its certificate.
//!
//! Joining is the last thing asked of it over Bluetooth: one that can't
//! hold both at once drops Bluetooth as it joins, so its endpoints are read
//! before, and an answer lost there says nothing. The fail-safe is armed
//! again for as long as the device says joining takes ([`JOIN_SECS`] at
//! most), and what follows is the pairing of a device on the network.

use rs_matter::dm::clusters::decl::general_commissioning::RegulatoryLocationTypeEnum;
use rs_matter::dm::clusters::decl::network_commissioning::{
    NetworkCommissioningClient as _, NetworkCommissioningStatusEnum,
};
use rs_matter::transport::network::BtAddr;

use super::*;
use crate::bluetooth::{self, Nearby};
use crate::thread::ThreadDataset;
use crate::wifi::Wifi;

/// How long connecting to a device over Bluetooth may take, before its
/// session is opened.
const CONNECT_SECS: u64 = 25;

/// How long a device is given to join, whatever it asks for: at least the
/// first, at most the second.
const JOIN_SECS: core::ops::RangeInclusive<u16> = 20..=60;

/// The country a device is told it is in: none, so that it keeps to what
/// every country allows.
const NO_COUNTRY: &str = "XX";

/// The network a device out of its box is given.
#[derive(Clone, Copy)]
pub(super) enum Joins<'a> {
    Wifi(&'a Wifi),
    Thread(&'a ThreadDataset),
}

impl<'a> Joins<'a> {
    fn network(self) -> Network {
        match self {
            Joins::Wifi(_) => Network::Wifi,
            Joins::Thread(_) => Network::Thread,
        }
    }

    /// What Matter names it by: a Wi-Fi network by its name, a Thread one
    /// by its extended PAN ID.
    fn id(self) -> &'a [u8] {
        match self {
            Joins::Wifi(wifi) => wifi.ssid(),
            Joins::Thread(dataset) => dataset.network_id(),
        }
    }
}

/// The connection's key that gives `network`'s credentials.
fn key(network: Network) -> &'static str {
    match network {
        Network::Thread => "`thread:`",
        Network::Wifi | Network::Ethernet => "`wifi:`",
    }
}

impl<C: Crypto> Node<'_, C> {
    /// Whether a device out of its box has a network to join, so that one
    /// is looked for over Bluetooth in earnest.
    pub(super) fn gives_a_network(&self) -> bool {
        self.config.wifi.is_some() || self.config.thread.is_some()
    }

    /// A PASE session over Bluetooth with `device`, which `nearby` found.
    pub(super) async fn open_nearby(
        &self,
        nearby: &Nearby<'_>,
        device: BtAddr,
        code: &Code,
    ) -> Result<u32, Unopened> {
        match self
            .cancellable(CONNECT_SECS, async { Ok(nearby.talk(device).await) })
            .await
        {
            Ok(true) => {}
            Err(Failure::Stopped) => return Err(Unopened::Stopped),
            Ok(false) | Err(_) => return Err(Unopened::Unconnected),
        }
        let crypto = pase::Bounded::new(self.crypto);
        let opening =
            Exchange::establish_pase(self.matter, &crypto, Address::Btp(device), *code.passcode);
        let opened = self
            .cancellable(STEP_SECS, async {
                let mut opening = pin!(opening);
                let mut lost = pin!(nearby.lost());
                match select(&mut opening, &mut lost).await {
                    Either::First(opened) => opened.map(Some),
                    Either::Second(()) => Ok(None),
                }
            })
            .await;
        match opened {
            Ok(Some(session)) => Ok(session),
            Ok(None) => Err(Unopened::Unconnected),
            Err(Failure::Stopped) => Err(Unopened::Stopped),
            Err(Failure::Late) => Err(Unopened::Unanswered),
            Err(Failure::Matter(error)) => Err(unopened(&error, crypto.refused())),
        }
    }

    /// The network to give a device reached over Bluetooth, `None` for one
    /// on Ethernet; `no_network` when it needs one the connection doesn't
    /// have. Asked once it is attested, before it is given anything. A
    /// refusal here isn't its attestation's, which passed: joining is what
    /// a device with no network fails, and one that doesn't say which it
    /// needs fails before its certificate, which is next.
    pub(super) async fn needs(
        &self,
        request: &PairRequest,
        session: u32,
        fail_safe_until: u64,
    ) -> Result<Option<Joins<'_>>, Ended> {
        let network = self.network(session).await.map_err(|failure| {
            self.step(request, Step::Issuing, Some(fail_safe_until));
            failure.ended("reading which network it joins", Refusal::Refused)
        })?;
        let (given, kind) = match network {
            Network::Ethernet => return Ok(None),
            Network::Wifi => (self.config.wifi.as_ref().map(Joins::Wifi), "Wi-Fi"),
            Network::Thread => (self.config.thread.as_ref().map(Joins::Thread), "Thread"),
        };
        given.map(Some).ok_or_else(|| {
            self.step(request, Step::Joining(network), Some(fail_safe_until));
            Ended {
                refusal: Refusal::NoNetwork,
                detail: format!(
                    "it joins a {kind} network, and the connection has no {} to give it",
                    key(network)
                ),
                holds: false,
                route: false,
            }
        })
    }

    /// Gives the device the network `joins` names and has it join. `Ok` when its
    /// fail-safe passes, once it has joined, or may have.
    pub(super) async fn join(
        &self,
        request: &PairRequest,
        nearby: &Nearby<'_>,
        session: u32,
        joins: Joins<'_>,
    ) -> Result<u64, Ended> {
        let network = joins.network();
        let doing = format!("giving it the network {} names", key(network));
        let asked = |failure: Failure| failure.ended(&doing, Refusal::Refused);
        // One that doesn't say how long joining takes is given the longest:
        // if it has stopped answering, the next question is what fails.
        let takes = match self
            .bounded(STEP_SECS, async {
                Ok(self
                    .exchange(session)?
                    .network_commissioning()
                    .connect_max_time_seconds_read(ROOT)
                    .await
                    .map_or(*JOIN_SECS.end(), u16::from)
                    .clamp(*JOIN_SECS.start(), *JOIN_SECS.end()))
            })
            .await
        {
            Ok(takes) => takes,
            Err(Failure::Stopped) => return Err(Ended::stopped()),
            Err(_) => *JOIN_SECS.end(),
        };
        // Kept before the device has it, so no server that takes over ends
        // the pairing too soon.
        let secs = FAIL_SAFE_SECS + takes;
        let fail_safe_until = now_unix() + u64::from(secs);
        self.step(request, Step::Joining(network), Some(fail_safe_until));
        self.arm(session, secs).await.map_err(asked)?;
        self.regulate(session).await.map_err(asked)?;

        let added = self
            .bounded(STEP_SECS, async {
                let exchange = self.exchange(session)?;
                let device = exchange.network_commissioning();
                match joins {
                    Joins::Wifi(wifi) => {
                        let handle = device
                            .add_or_update_wi_fi_network(ROOT, |req| {
                                req.ssid(OctetStr::new(wifi.ssid()))?
                                    .credentials(OctetStr::new(wifi.password()))?
                                    .breadcrumb(None)?
                                    .end()
                            })
                            .await?;
                        let status = handle.response()?.networking_status()?;
                        handle.complete().await?;
                        Ok(status)
                    }
                    Joins::Thread(dataset) => {
                        let handle = device
                            .add_or_update_thread_network(ROOT, |req| {
                                req.operational_dataset(OctetStr::new(dataset.tlvs()))?
                                    .breadcrumb(None)?
                                    .end()
                            })
                            .await?;
                        let status = handle.response()?.networking_status()?;
                        handle.complete().await?;
                        Ok(status)
                    }
                }
            })
            .await
            .map_err(asked)?;
        if added != NetworkCommissioningStatusEnum::Success {
            return Err(unjoined(network, added));
        }

        let joining = async {
            let handle = self
                .exchange(session)?
                .network_commissioning()
                .connect_network(ROOT, |req| {
                    req.network_id(OctetStr::new(joins.id()))?
                        .breadcrumb(None)?
                        .end()
                })
                .await?;
            let status = handle.response()?.networking_status()?;
            // Its answer is in, and Bluetooth may be gone by now.
            let _ = handle.complete().await;
            Ok(status)
        };
        let joined = self
            .bounded(u64::from(takes) + STEP_SECS / 2, async {
                let mut joining = pin!(joining);
                let mut lost = pin!(nearby.lost());
                match select(&mut joining, &mut lost).await {
                    Either::First(status) => status.map(Some),
                    Either::Second(()) => Ok(None),
                }
            })
            .await;
        match joined {
            Ok(Some(NetworkCommissioningStatusEnum::Success) | None) => {}
            Ok(Some(status)) => return Err(unjoined(network, status)),
            Err(Failure::Stopped) => return Err(Ended::stopped()),
            Err(Failure::Matter(error)) if answered_status(&error).is_some() => {
                return Err(asked(Failure::Matter(error)));
            }
            // It may have joined all the same: the network says.
            Err(Failure::Matter(_) | Failure::Late) => {}
        }
        Ok(fail_safe_until)
    }

    /// Tells a device with a radio which rules it keeps to: those of
    /// outdoors and of no country, the strictest, unless it is made for
    /// one place. A device that refuses keeps to its own.
    async fn regulate(&self, session: u32) -> Result<(), Failure> {
        let place = self
            .bounded(STEP_SECS, async {
                Ok(self
                    .exchange(session)?
                    .general_commissioning()
                    .location_capability_read(ROOT)
                    .await
                    .ok())
            })
            .await?;
        let place = match place {
            Some(RegulatoryLocationTypeEnum::Indoor) => RegulatoryLocationTypeEnum::Indoor,
            _ => RegulatoryLocationTypeEnum::Outdoor,
        };
        self.bounded(STEP_SECS, async {
            let told = async {
                let handle = self
                    .exchange(session)?
                    .general_commissioning()
                    .set_regulatory_config(ROOT, |req| {
                        req.new_regulatory_config(place)?
                            .country_code(NO_COUNTRY)?
                            .breadcrumb(0)?
                            .end()
                    })
                    .await?;
                handle.complete().await
            };
            if let Err(error) = told.await {
                log::info!(
                    "matter: the device kept its own radio rules, rs-matter error {}",
                    error.code() as u32
                );
            }
            Ok(())
        })
        .await
    }

    /// The network its network commissioning cluster names, Ethernet for a
    /// device without one.
    pub(super) async fn network(&self, session: u32) -> Result<Network, Failure> {
        self.bounded(STEP_SECS, async {
            Ok(self
                .exchange(session)?
                .network_commissioning()
                .feature_map_read(ROOT)
                .await
                .map_or(Network::Ethernet, Network::from_features))
        })
        .await
    }
}

/// Why no device was found, and what Bluetooth had to do with it.
pub(super) fn not_found(
    discriminator: Discriminator,
    unroutable: bool,
    nearby: &Nearby<'_>,
    joins: bool,
) -> Ended {
    let detail = if unroutable {
        format!(
            "a device answered, but only from addresses this machine has no route to; {}",
            crate::route::ADVICE
        )
    } else {
        let shown = discriminator.shown();
        match nearby.trouble() {
            // Said only where the connection asks for Bluetooth.
            Some(why) if joins && !nearby.looked() => format!(
                "no device with discriminator {shown} answered on the network within {FIND_SECS} seconds, and Bluetooth wasn't searched: {why}"
            ),
            _ if nearby.looked() => hinted(format!(
                "no device with discriminator {shown} answered on the network or over Bluetooth within {FIND_SECS} seconds"
            )),
            _ => format!(
                "no device with discriminator {shown} answered on the network within {FIND_SECS} seconds"
            ),
        }
    };
    Ended {
        refusal: Refusal::NotFound,
        detail,
        holds: false,
        route: unroutable,
    }
}

/// `detail`, with what this system needs for Bluetooth.
pub(super) fn hinted(detail: String) -> String {
    match bluetooth::HINT {
        Some(hint) => format!("{detail}; {hint}"),
        None => detail,
    }
}

/// Why the device didn't join `network`, by the status it gave: never what
/// it wrote beside it, which is its own to choose.
fn unjoined(network: Network, status: NetworkCommissioningStatusEnum) -> Ended {
    use NetworkCommissioningStatusEnum as Status;
    let thread = network == Network::Thread;
    let detail = match status {
        Status::OutOfRange if thread => "it doesn't take the network's dataset",
        Status::OutOfRange => "it doesn't take the network's name or password",
        Status::BoundsExceeded => "it holds as many networks as it can",
        Status::NetworkNotFound | Status::NetworkIDNotFound if thread => {
            "it doesn't see the network `thread:` names, as when no router of the network is near it, or the network has changed since its dataset was copied"
        }
        Status::NetworkNotFound | Status::NetworkIDNotFound => {
            "it doesn't see the network `wifi:` names, as when the network is only on 5 GHz and the device only on 2.4"
        }
        Status::AuthFailure if thread => "the network didn't take the key `thread:` gives",
        Status::AuthFailure => "the network didn't take the password `wifi:` gives",
        Status::UnsupportedSecurity => "it can't use the network's security",
        Status::RegulatoryError => "its radio rules keep it off the network",
        Status::IPV6Failed | Status::IPBindFailed => {
            "it joined the network and was given no address"
        }
        _ if thread => "it couldn't join the network `thread:` names",
        _ => "it couldn't join the network `wifi:` names",
    };
    Ended {
        refusal: Refusal::Refused,
        detail: detail.to_string(),
        holds: false,
        route: false,
    }
}

/// Why a device that was given a network wasn't reached on it: `ended`, or,
/// where `route` says that it is there at addresses this machine has no
/// route to, as behind a border router whose routes it doesn't take, that.
pub(super) fn stranded(ended: Ended, route: Option<bool>) -> Ended {
    if route != Some(false) {
        return ended;
    }
    Ended {
        detail: format!(
            "it joined the network, but only at addresses this machine has no route to; {}",
            crate::route::ADVICE
        ),
        route: true,
        ..ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_no_route_reaches_is_said_to_have_joined() {
        let late = || Failure::Late.ended("finding it", Refusal::TimedOut);
        let told = stranded(late(), Some(false));
        assert!(told.route && !told.holds);
        assert_eq!(told.refusal, Refusal::TimedOut);
        assert!(
            told.detail.contains(crate::route::ADVICE),
            "{}",
            told.detail
        );
        // One that isn't there at all, or that a route reaches.
        for route in [None, Some(true)] {
            let told = stranded(late(), route);
            assert!(!told.route);
            assert_eq!(told.detail, late().detail);
        }
    }

    #[test]
    fn a_refused_network_is_named_by_its_own_key() {
        use NetworkCommissioningStatusEnum as Status;
        for status in [
            Status::NetworkNotFound,
            Status::AuthFailure,
            Status::OtherConnectionFailure,
        ] {
            let of = |network| unjoined(network, status).detail;
            assert!(of(Network::Thread).contains("`thread:`"), "{status:?}");
            assert!(of(Network::Wifi).contains("`wifi:`"), "{status:?}");
        }
    }
}
