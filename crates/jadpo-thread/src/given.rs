//! What Jadpo tells its Thread network as its border router, in the network
//! data, where devices look: the address range each makes itself an address
//! in, which the home's network can reach (chunk MT17), and what they reach
//! through Jadpo (chunk MT19).
//!
//! The `openthread` crate reads the ranges a network has and has no safe
//! call that gives it one, nor any for a route, so this file has the
//! `unsafe` that takes: six calls of OpenThread's C interface, in
//! [`OpenThread::with_instance`], which gives the instance only while
//! nothing else uses it, and one read of an address it wrote, which C has as
//! a union. What must hold for the calls is what must for those in
//! `advert.rs`:
//!
//! - they run on the thread OpenThread runs on, which `thread` not being
//!   `Send` sees to;
//! - OpenThread keeps no pointer it is given: each points at a value on
//!   this stack, which it copies before it returns;
//! - none of them calls back into this crate or `openthread`'s.
#![allow(unsafe_code)]

use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::Instant;

use openthread::sys::{
    OT_NETWORK_DATA_ITERATOR_INIT, otBorderRouterAddOnMeshPrefix, otBorderRouterAddRoute,
    otBorderRouterConfig, otBorderRouterRegister, otBorderRouterRemoveOnMeshPrefix,
    otBorderRouterRemoveRoute, otError_OT_ERROR_NONE, otExternalRouteConfig, otIp6Prefix,
    otNetDataGetNextRoute, otRoutePreference_OT_ROUTE_PREFERENCE_LOW,
};
use openthread::{OpenThread, OtBorderRouterConfig, OtRoutePreference};

use crate::advert::wait;
use crate::border::nat64::Mapped;
use crate::border::nd::Prefix;
use crate::border::{Beyond, Whose as Nat64};

/// The most routes looked at: a network's data holds fewer.
const ROUTES: usize = 64;

/// Whose range the network has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Whose {
    /// None yet.
    Nobodys,
    Ours,
    Anothers(Prefix),
}

/// What the network is told is reached through Jadpo.
#[derive(Debug, Default)]
pub(crate) struct Ways(Vec<Way>);

/// A range that is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// Of the home's network.
    Home(Prefix),
    /// Of its hosts with no IPv6.
    Nat64(Mapped),
}

/// Another border router's range for hosts with no IPv6.
#[derive(Clone, Copy, Debug)]
struct Other {
    low: bool,
    address: Ipv6Addr,
}

impl Ways {
    /// Tells the network of what is `beyond` Jadpo, and of nothing else:
    /// but for hosts with no IPv6 where another border router reaches them.
    /// Called each time the network may have changed.
    pub(crate) fn keep(&mut self, thread: &OpenThread<'_>, beyond: &Beyond) -> Nat64 {
        let others = others(thread);
        let own = beyond.nat64;
        let said = own.is_some_and(|own| self.0.contains(&Way::Nat64(own)));
        let own = own.filter(|own| !yields(*own, said, &others));
        let ranges = beyond.ranges.iter().map(|range| Way::Home(*range));
        let wanted: Vec<Way> = ranges.chain(own.map(Way::Nat64)).collect();
        for gone in self.0.extract_if(.., |way| !wanted.contains(way)) {
            unroute(thread, gone);
        }
        for way in wanted {
            // One there is no room for is asked for again.
            if !self.0.contains(&way) && route(thread, way) {
                self.0.push(way);
            }
        }
        match own {
            Some(own) if self.0.contains(&Way::Nat64(own)) => Nat64::Ours,
            _ if !others.is_empty() => Nat64::Anothers,
            _ => Nat64::Nobodys,
        }
    }

    /// Takes them all back.
    pub(crate) fn withdraw(&mut self, thread: &OpenThread<'_>) {
        for way in self.0.drain(..) {
            unroute(thread, way);
        }
    }
}

/// Whether Jadpo's `own` range for hosts with no IPv6 gives way to one of
/// the `others`: a network needs one, so any does before `own` is `said`,
/// and then one more preferred, or as little and lower.
fn yields(own: Mapped, said: bool, others: &[Other]) -> bool {
    let own = own.address(Ipv4Addr::UNSPECIFIED);
    let wins = |one: &Other| !said || !one.low || one.address < own;
    others.iter().any(wins)
}

/// The range Jadpo gives.
#[derive(Debug, Default)]
pub(crate) struct Given {
    said: Option<Prefix>,
    /// When it will be, unless another is found first.
    due: Option<Instant>,
}

impl Given {
    /// Gives the network the range `own`, unless it has another border
    /// router's among those `there`: a network has one, so its devices have
    /// one address each. Of two given at once one goes, by a rule each
    /// border router knows. Called each time the network may have changed.
    pub(crate) fn keep(
        &mut self,
        thread: &OpenThread<'_>,
        own: Prefix,
        there: &[OtBorderRouterConfig],
    ) -> Whose {
        if self.said.is_some_and(|said| said != own) {
            self.withdraw(thread);
        }
        if let Some(other) = gives_way(own, self.said.is_some(), there) {
            self.withdraw(thread);
            return Whose::Anothers(other);
        }
        if self.said.is_none() {
            let now = Instant::now();
            if now < *self.due.get_or_insert_with(|| now + wait()) || !add(thread, own) {
                return Whose::Nobodys;
            }
            self.said = Some(own);
        }
        // Once the network's leader has it.
        match there.iter().any(|one| prefix(one) == Some(own)) {
            true => Whose::Ours,
            false => Whose::Nobodys,
        }
    }

    /// Takes it back.
    pub(crate) fn withdraw(&mut self, thread: &OpenThread<'_>) {
        self.due = None;
        if let Some(said) = self.said.take() {
            remove(thread, said);
        }
    }

    pub(crate) fn is_said(&self) -> bool {
        self.said.is_some()
    }
}

/// The range in `one` if it is one devices make addresses in, to be reached
/// at from other networks.
fn prefix(one: &OtBorderRouterConfig) -> Option<Prefix> {
    let used = one.on_mesh && one.slaac && one.stable && one.prefered && !one.domain_prefix;
    let (address, length) = one.prefix;
    let prefix = Prefix::of(address);
    (used && length == Prefix::LENGTH && prefix.is_for_hosts()).then_some(prefix)
}

/// Which of `there` takes the place of `own`, the best of them: any does
/// before `own` is `said`, and then one more preferred, or as little and
/// lower. Another Jadpo on this network gives the same.
fn gives_way(own: Prefix, said: bool, there: &[OtBorderRouterConfig]) -> Option<Prefix> {
    let others = there.iter().filter_map(|one| {
        let low = one.preference == OtRoutePreference::OtRoutePreferenceLow;
        let other = prefix(one)?;
        (other != own && (!said || !low || other < own)).then_some((low, other))
    });
    others.min().map(|(_, other)| other)
}

/// Adds the range to this machine's part of the network data, which
/// OpenThread then keeps the network's leader told of. It says nothing of
/// the rest of the internet, which isn't reached through Jadpo.
fn add(thread: &OpenThread<'_>, range: Prefix) -> bool {
    let mut config = otBorderRouterConfig {
        mPrefix: written(range),
        ..Default::default()
    };
    config.set_mPreference(otRoutePreference_OT_ROUTE_PREFERENCE_LOW);
    config.set_mPreferred(true);
    config.set_mSlaac(true);
    config.set_mOnMesh(true);
    config.set_mStable(true);
    thread.with_instance(|instance| {
        // SAFETY: `instance` is live for these calls, and the first copies
        // from `config`.
        unsafe {
            otBorderRouterAddOnMeshPrefix(instance, &raw const config) == otError_OT_ERROR_NONE
                && otBorderRouterRegister(instance) == otError_OT_ERROR_NONE
        }
    })
}

fn remove(thread: &OpenThread<'_>, range: Prefix) {
    let range = written(range);
    thread.with_instance(|instance| {
        // SAFETY: `instance` is live for these calls, and the first reads
        // `range` alone.
        unsafe {
            otBorderRouterRemoveOnMeshPrefix(instance, &raw const range);
            otBorderRouterRegister(instance);
        }
    });
}

/// Adds a route to this machine's part of the network data, which any other
/// to the same place is taken before.
fn route(thread: &OpenThread<'_>, way: Way) -> bool {
    let mut config = otExternalRouteConfig {
        mPrefix: way.written(),
        ..Default::default()
    };
    config.set_mPreference(otRoutePreference_OT_ROUTE_PREFERENCE_LOW);
    config.set_mNat64(matches!(way, Way::Nat64(_)));
    config.set_mStable(true);
    thread.with_instance(|instance| {
        // SAFETY: `instance` is live for these calls, and the first copies
        // from `config`.
        unsafe {
            otBorderRouterAddRoute(instance, &raw const config) == otError_OT_ERROR_NONE
                && otBorderRouterRegister(instance) == otError_OT_ERROR_NONE
        }
    })
}

fn unroute(thread: &OpenThread<'_>, way: Way) {
    let range = way.written();
    thread.with_instance(|instance| {
        // SAFETY: `instance` is live for these calls, and the first reads
        // `range` alone.
        unsafe {
            otBorderRouterRemoveRoute(instance, &raw const range);
            otBorderRouterRegister(instance);
        }
    });
}

/// The ranges for hosts with no IPv6 other border routers give the network.
fn others(thread: &OpenThread<'_>) -> Vec<Other> {
    let mut found = Vec::new();
    let mut at = OT_NETWORK_DATA_ITERATOR_INIT;
    for _ in 0..ROUTES {
        let mut one = otExternalRouteConfig::default();
        let more = thread.with_instance(|instance| {
            // SAFETY: `instance` is live for the call, which reads and
            // writes `at` and writes `one`, and keeps neither.
            unsafe { otNetDataGetNextRoute(instance, &raw mut at, &raw mut one) }
        });
        if more != otError_OT_ERROR_NONE {
            break;
        }
        if one.mNat64() && !one.mNextHopIsThisDevice() {
            // SAFETY: each of the union's fields is the same sixteen bytes,
            // which are any there can be.
            let octets = unsafe { one.mPrefix.mPrefix.mFields.m8 };
            found.push(Other {
                low: one.mPreference() == otRoutePreference_OT_ROUTE_PREFERENCE_LOW,
                address: Ipv6Addr::from(octets),
            });
        }
    }
    found
}

/// Where a device of the network has the host `address`, which has no IPv6,
/// by what the network's data says.
#[cfg(feature = "testing")]
pub(crate) fn mapped(thread: &OpenThread<'_>, address: Ipv4Addr) -> Option<Ipv6Addr> {
    let range = others(thread).first()?.address;
    Some(Ipv6Addr::from(
        range.to_bits() | u128::from(address.to_bits()),
    ))
}

impl Way {
    fn written(self) -> otIp6Prefix {
        match self {
            Way::Home(range) => written(range),
            Way::Nat64(range) => prefixed(range.address(Ipv4Addr::UNSPECIFIED), Mapped::LENGTH),
        }
    }
}

fn written(range: Prefix) -> otIp6Prefix {
    prefixed(range.address(0), Prefix::LENGTH)
}

fn prefixed(address: Ipv6Addr, length: u8) -> otIp6Prefix {
    let mut written = otIp6Prefix {
        mLength: length,
        ..Default::default()
    };
    written.mPrefix.mFields.m8 = address.octets();
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    fn given(range: &str, preference: OtRoutePreference) -> OtBorderRouterConfig {
        OtBorderRouterConfig {
            prefix: (range.parse().unwrap(), 64),
            preference,
            prefered: true,
            slaac: true,
            dhcp: false,
            configure: false,
            default_route: false,
            on_mesh: true,
            stable: true,
            nd_dns: false,
            domain_prefix: false,
            rloc16: 0,
        }
    }

    /// Before Jadpo gives one, any will do; after, one of the two goes, and
    /// the other border router knows which.
    #[test]
    fn a_network_has_one_range() {
        use OtRoutePreference::{OtRoutePreferenceLow as LOW, OtRoutePreferenceMed as MED};
        let own = Prefix::of("fd55::".parse().unwrap());
        for (range, preference, before, after) in [
            ("fd11::", LOW, true, true),
            ("fd99::", LOW, true, false),
            ("fd99::", MED, true, true),
            ("2001:db8::", LOW, true, true),
            // Another Jadpo's of this network.
            ("fd55::", LOW, false, false),
            ("fe80::", MED, false, false),
        ] {
            let there = [given(range, preference)];
            assert_eq!(gives_way(own, false, &there).is_some(), before, "{range}");
            assert_eq!(gives_way(own, true, &there).is_some(), after, "{range}");
        }
    }

    /// The same of the range for hosts with no IPv6.
    #[test]
    fn a_network_has_one_range_for_hosts_with_no_ipv6() {
        let own = Mapped::new([0xFD, 0x55, 0, 0, 0, 0, 0, 0x64, 0, 0, 0, 0]);
        let of = |address: &str, low| Other {
            low,
            address: address.parse().unwrap(),
        };
        assert!(!yields(own, false, &[]) && !yields(own, true, &[]));
        for (address, low, after) in [
            ("fd11::", true, true),
            ("fd99::", true, false),
            ("fd99::", false, true),
            ("64:ff9b::", true, true),
        ] {
            let others = [of(address, low)];
            assert!(yields(own, false, &others), "{address}");
            assert_eq!(yields(own, true, &others), after, "{address}");
        }
    }

    /// Those devices make no address in, or none to be reached at.
    #[test]
    fn another_kind_of_range_leaves_the_network_without_one() {
        let own = Prefix::of("fd55::".parse().unwrap());
        let changes: [fn(&mut OtBorderRouterConfig); 6] = [
            |one| one.on_mesh = false,
            |one| one.slaac = false,
            |one| one.stable = false,
            |one| one.prefered = false,
            |one| one.domain_prefix = true,
            |one| one.prefix.1 = 48,
        ];
        for (at, change) in changes.into_iter().enumerate() {
            let mut one = given("fd11::", OtRoutePreference::OtRoutePreferenceHigh);
            change(&mut one);
            assert_eq!(gives_way(own, false, &[one]), None, "{at}");
        }
    }
}
