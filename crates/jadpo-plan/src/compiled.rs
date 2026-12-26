//! What compiled code names by number (chunk 8.1f): each outside call's
//! site, and what the boundary needs of each action and fixture.

use std::collections::{BTreeMap, HashMap};

use jadpo_std::compiled::{ActionPlan, CallPlan};

use crate::{CallablePlan, Decoded};

/// Each outside call's site, numbered in callable and site order, and
/// its number by its callable's and site's.
pub(crate) fn calls(callables: &[CallablePlan]) -> (Vec<CallPlan>, HashMap<(u32, u32), u32>) {
    let mut calls = Vec::new();
    let mut call_numbers = HashMap::new();
    for (number, callable) in callables.iter().enumerate() {
        for (at, site) in callable.sites.iter().enumerate() {
            let call = match &site.decoded {
                Decoded::Provider(call) => CallPlan::Provider(call.clone()),
                Decoded::Generate(generate) => CallPlan::Generate((**generate).clone()),
                Decoded::Stream(stream) => CallPlan::Stream((**stream).clone()),
                Decoded::Embed(embed) => CallPlan::Embed((**embed).clone()),
                Decoded::Matter(call) => CallPlan::Matter((**call).clone()),
                _ => continue,
            };
            let key = (
                u32::try_from(number).unwrap_or(u32::MAX),
                u32::try_from(at).unwrap_or(u32::MAX),
            );
            call_numbers.insert(key, u32::try_from(calls.len()).unwrap_or(u32::MAX));
            calls.push(call);
        }
    }
    (calls, call_numbers)
}

/// What the boundary needs of each action and fixture, by its number.
pub(crate) fn actions(callables: &[CallablePlan]) -> BTreeMap<u32, ActionPlan> {
    callables
        .iter()
        .enumerate()
        .filter(|(_, callable)| callable.is_action())
        .map(|(number, callable)| {
            (
                u32::try_from(number).unwrap_or(u32::MAX),
                ActionPlan {
                    key: callable.key.as_str().to_string(),
                    isolation: callable.isolation,
                    gate: callable.gate.clone(),
                    outbox: callable.outbox.clone(),
                    store: callable.store.clone(),
                    record: callable.record.clone(),
                },
            )
        })
        .collect()
}
