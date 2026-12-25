//! Holding the app's Matter fabric (area 11, "Where it runs"; chunk MT1):
//! what a native server runs beside its tick, on its first worker, when
//! its plan keeps a `Driver.matter` connection.
//!
//! Of a deployable's servers one holds the fabric, by a lock in the events
//! store ([`crate::Database::hold`]); the others wait as standbys: each
//! answers `/health/ready` as not ready and serves nothing else
//! ([`standby`]), tries for the lock every few seconds, and takes the
//! fabric within ten seconds of its holder stopping. The holder makes the
//! fabric's row in `jadpo_matter_fabric` the first time, reads the next
//! node id and how many devices it has, and checks it still holds the lock
//! as long as it runs. What a fabric is, and the devices on it, is the
//! native host's controller's ([`Controller`]); this only says when this
//! server holds it.

use std::rc::Rc;

use jadpo_std::matter::Standing;

use crate::program::race::{First, race};
use crate::{Executor, Host, SqlValue};

/// Makes the fabric's row, the first time a server holds it: its id and
/// the node id the first device is given, which only grows.
pub const MAKE: &str = "INSERT INTO \"jadpo_matter_fabric\" (\"fabric_id\", \"next_node_id\", \"made_at\") VALUES ($1, $2, $3) ON CONFLICT (\"fabric_id\") DO NOTHING";

/// The fabric's next node id, and how many devices it has.
pub const READ: &str = "SELECT \"f\".\"next_node_id\", (SELECT count(*) FROM \"jadpo_matter_devices\" AS \"d\" WHERE \"d\".\"fabric_id\" = \"f\".\"fabric_id\") FROM \"jadpo_matter_fabric\" AS \"f\" WHERE \"f\".\"fabric_id\" = $1";

/// What the events store says of a fabric as a server takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The node id the next device paired is given.
    pub next_node_id: i64,
    /// How many devices the fabric has.
    pub devices: i64,
}

/// A Matter connection's controller, as the native host runs it: one a
/// process, shared by its workers.
pub trait Controller {
    /// Where this server stands with the fabric now.
    fn standing(&self) -> Standing;

    /// The fabric's id, as its setting holds it, in 16 hexadecimal digits;
    /// `None` for `jadpo dev`'s stand-in, which has no fabric to hold.
    fn fabric_id(&self) -> Option<String>;

    /// This server holds the fabric now, which the store keeps as `kept`.
    fn took(&self, kept: Kept);

    /// This server holds it no more: it is stopping, or lost its lock.
    fn lost(&self);

    /// How many of the fabric's devices answer now, and how many it has:
    /// what `/health/ready` lists, never failing for a device that is off.
    fn devices(&self) -> (u64, u64);
}

/// What `/health/ready` lists for the Matter connection `controller`
/// runs, under `integrations`: where this server stands with the fabric,
/// and how many of its devices answer of how many it has, never failing
/// for a device that is off: `{"fabric":"held","reachable":2,"devices":3}`.
pub fn health(controller: &dyn Controller) -> String {
    let (reachable, devices) = controller.devices();
    format!(
        "{{\"fabric\":\"{}\",\"reachable\":{reachable},\"devices\":{devices}}}",
        controller.standing().name()
    )
}

/// The app's Matter connection, by name, when the plan keeps one.
pub fn connection(executor: &dyn Executor) -> Option<&str> {
    jadpo_std::connections::matter(executor.plan().connections)
}

/// Whether this server waits as a standby for the fabric another holds,
/// and so serves nothing but its health checks.
pub fn standby(executor: &dyn Executor, host: &dyn Host) -> bool {
    connection(executor)
        .and_then(|name| host.matter(name))
        .is_some_and(|controller| controller.standing() == Standing::Standby)
}

/// Holds the fabric of `executor`'s Matter connection whenever this server
/// has its lock, on `host`, until it begins to shut down.
pub async fn hold(executor: &dyn Executor, host: &dyn Host) {
    let Some(name) = connection(executor) else {
        return;
    };
    let Some(controller) = host.matter(name) else {
        return;
    };
    let Some(fabric_id) = controller.fabric_id() else {
        return;
    };
    let plan = executor.plan();
    // The events store, as a device's socket finds it (chunk WS4): the
    // one `events: { store: }` names, or else the one the app's queues
    // and outbox are kept in.
    let Some(store) = plan
        .events()
        .and_then(|events| events.plan.store.clone())
        .or_else(|| {
            plan.receiving()
                .and_then(|receiving| receiving.queues.first().map(|queue| queue.store.clone()))
        })
        .or_else(|| {
            plan.schedules()
                .and_then(|schedules| schedules.stores.first().cloned())
        })
    else {
        return;
    };
    let key = jadpo_std::matter::lock_key(name);
    loop {
        let Some(database) = host.database(&store) else {
            return;
        };
        let held = match race(host.stopping(), database.hold(key)).await {
            First::Left(()) => return,
            First::Right(Ok(Some(held))) => Some(held),
            First::Right(Ok(None) | Err(_)) => None,
        };
        if let Some(held) = held {
            match race(
                host.stopping(),
                holding(host, &store, &fabric_id, &controller, &*held),
            )
            .await
            {
                First::Left(()) => {
                    controller.lost();
                    return;
                }
                First::Right(()) => controller.lost(),
            }
        }
        if let First::Left(()) = race(
            host.stopping(),
            host.sleep(jadpo_std::matter::LOCK_CHECK_MS),
        )
        .await
        {
            return;
        }
    }
}

/// While `held` is: the fabric's row made and read, then its lock checked
/// every few seconds. Ends when the lock is lost, or the store can't say
/// what it keeps of the fabric.
async fn holding(
    host: &dyn Host,
    store: &str,
    fabric_id: &str,
    controller: &Rc<dyn Controller>,
    held: &dyn crate::HeldLock,
) {
    let Some(database) = host.database(store) else {
        return;
    };
    let now = host.now_ms().unwrap_or_default();
    let made = database
        .query_once(
            MAKE,
            &[
                SqlValue::Text(fabric_id.to_string()),
                SqlValue::Int8(jadpo_std::matter::FIRST_DEVICE_NODE_ID),
                crate::outbox::micros(now),
            ],
        )
        .await;
    if made.is_err() {
        return;
    }
    let Ok(rows) = database
        .query_once(READ, &[SqlValue::Text(fabric_id.to_string())])
        .await
    else {
        return;
    };
    let int = |at: usize| {
        rows.first().and_then(|row| match row.get(at) {
            Some(SqlValue::Int8(value)) => Some(*value),
            Some(SqlValue::Int4(value)) => Some(i64::from(*value)),
            _ => None,
        })
    };
    let (Some(next_node_id), Some(devices)) = (int(0), int(1)) else {
        return;
    };
    controller.took(Kept {
        next_node_id,
        devices,
    });
    loop {
        host.sleep(jadpo_std::matter::LOCK_CHECK_MS).await;
        if !held.still_held().await {
            return;
        }
    }
}
