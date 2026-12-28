//! The address range Jadpo gives its Thread network as its border router
//! (chunk MT17), in the network data, where devices look for one: each
//! makes itself an address there, which the home's network can reach.
//!
//! The `openthread` crate reads the ranges a network has and has no safe
//! call that gives it one, so this file has the `unsafe` that takes: three
//! calls of OpenThread's C interface, in [`OpenThread::with_instance`],
//! which gives the instance only while nothing else uses it. What must hold
//! for them is what must for those in `advert.rs`:
//!
//! - they run on the thread OpenThread runs on, which `thread` not being
//!   `Send` sees to;
//! - OpenThread keeps no pointer it is given: each points at a value on
//!   this stack, which it copies before it returns;
//! - none of them calls back into this crate or `openthread`'s.
#![allow(unsafe_code)]

use std::time::Instant;

use openthread::sys::{
    otBorderRouterAddOnMeshPrefix, otBorderRouterConfig, otBorderRouterRegister,
    otBorderRouterRemoveOnMeshPrefix, otError_OT_ERROR_NONE, otIp6Prefix,
    otRoutePreference_OT_ROUTE_PREFERENCE_LOW,
};
use openthread::{OpenThread, OtBorderRouterConfig, OtRoutePreference};

use crate::advert::wait;
use crate::border::nd::Prefix;

/// Whose range the network has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Whose {
    /// None yet.
    Nobodys,
    Ours,
    Anothers(Prefix),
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

fn written(range: Prefix) -> otIp6Prefix {
    let mut written = otIp6Prefix {
        mLength: Prefix::LENGTH,
        ..Default::default()
    };
    written.mPrefix.mFields.m8 = range.address(0).octets();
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
