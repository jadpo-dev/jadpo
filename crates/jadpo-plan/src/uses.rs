//! What the callables a plan keeps call of an entity's own operations,
//! which decides the lookups, redemptions, exports and uploads it plans.

use std::collections::{BTreeSet, HashSet};

use jadpo_graph::Key;
use jadpo_graph::body::{Body, Callee};

use crate::Types;
use crate::declared::Found;

/// Each lookup the callables kept make (area 15, "Looking up one person
/// by email"; chunk 10.13b), by its entity's name and field.
pub(crate) fn looked_up(found: &[Found], types: &Types) -> BTreeSet<(String, String)> {
    found
        .iter()
        .flat_map(|(_, _, _, body)| {
            body.calls()
                .map(|(_, callee)| callee.clone())
                .collect::<Vec<_>>()
        })
        .filter_map(|callee| match callee {
            Callee::Entity { entity, operation } => jadpo_std::read::lookup_field(&operation)
                .map(|field| (types.name(&entity).to_string(), field.to_string())),
            _ => None,
        })
        .collect()
}

/// Each entity whose invitations the callables kept redeem (area 9,
/// "Joining by an invitation"; chunk F3), by its name.
pub(crate) fn redeemed(found: &[Found], types: &Types) -> BTreeSet<String> {
    found
        .iter()
        .flat_map(|(_, _, _, body)| {
            body.calls()
                .map(|(_, callee)| callee.clone())
                .collect::<Vec<_>>()
        })
        .filter_map(|callee| match callee {
            Callee::Entity { entity, operation }
                if operation == jadpo_check::policy::invitations::REDEEM =>
            {
                Some(types.name(&entity).to_string())
            }
            _ => None,
        })
        .collect()
}

/// Each person entity whose `export` `bodies` call (area 15, "Export").
pub(crate) fn exported(bodies: &[(Key, &Body)]) -> HashSet<Key> {
    bodies
        .iter()
        .flat_map(|(_, body)| body.calls())
        .filter_map(|(_, callee)| match callee {
            Callee::Entity { entity, operation } if operation == "export" => Some(entity.clone()),
            _ => None,
        })
        .collect()
}

/// Each `Entity.field_upload()` `bodies` call (area 16, "Uploading").
pub(crate) fn uploads(bodies: &[(Key, &Body)]) -> BTreeSet<(Key, String)> {
    bodies
        .iter()
        .flat_map(|(_, body)| body.calls())
        .filter_map(|(_, callee)| match callee {
            Callee::Entity { entity, operation } => jadpo_std::files::upload_field(operation)
                .map(|field| (entity.clone(), field.to_string())),
            _ => None,
        })
        .collect()
}
