//! Holding each device's socket (area 11, "The WebSocket driver"; chunk
//! WS4): what a native server runs beside its tick, on its first worker,
//! for each `Driver.websocket` connection its plan keeps.
//!
//! Of a deployable's servers one holds each socket, by a lock in the events
//! store ([`crate::Database::hold`]), so a device's messages are kept once;
//! the others try for the lock every few seconds and take the socket within
//! ten seconds of its holder stopping. The holder reads each text frame as
//! one of the connection's queue's messages, kept one at a time in the
//! order they came ([`crate::receiving::take`]), parks a frame it can't
//! read, and stops reading while the store can't take one. While the
//! socket is open it sends every second the deliveries due through it,
//! which a worker or server that doesn't hold it gives back
//! ([`crate::capability::Capability::elsewhere`]). The driver behind
//! [`Socket`] connects, reconnects with its waits, pings and closes after
//! a silence; this only says what to do with what it hears.

use std::rc::Rc;

use jadpo_std::receiving::{QueuePlan, QueueSource};

use crate::program::race::{First, join_all, race};
use crate::receiving::{Taken, system_ctx, take};
use crate::{Executor, Host, LocalFuture};

/// What a socket's driver heard next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// A text frame: one message.
    Text(String),
    /// A binary frame, which no event is: parked, as text may show it.
    Binary(Vec<u8>),
    /// The socket opened.
    Opened,
    /// The socket closed, or a try at opening it failed: why, never a
    /// secret, and whether the device refused the credential, certificate
    /// or subprotocol, which is logged as `misconfigured`.
    Closed { why: String, misconfigured: bool },
}

/// A WebSocket connection's socket, as the driver holds it: one per
/// worker, whose holder's is the one that connects.
pub trait Socket {
    /// What the device says next, or what became of the socket: connecting
    /// first, after the wait the last closing left. A frame partly read
    /// when it is dropped is kept for the next call.
    fn heard(&self) -> LocalFuture<'_, Heard>;

    /// Closes the socket, if it is open, and opens none until
    /// [`Socket::heard`] is next asked: this server no longer holds it.
    fn release(&self);

    /// Whether this worker's socket is open now.
    fn connected(&self) -> bool;

    /// The connection's state as every worker's `/health/ready` lists it:
    /// `connected` while the server holds the socket open, and otherwise
    /// `reconnecting`.
    fn state(&self) -> &'static str;
}

/// Holds each WebSocket connection's socket that `executor`'s plan
/// receives or publishes through, on `host`, until it begins to shut
/// down.
pub async fn hold(executor: &dyn Executor, host: &dyn Host) {
    let plan = executor.plan();
    // The events store: the one `events: { store: }` names, or else the
    // one the app's queues and outbox are kept in.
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
    let connections: Vec<String> = jadpo_std::connections::sockets(plan.connections)
        .map(str::to_string)
        .collect();
    let holding = connections.iter().filter_map(|connection| {
        let socket = host.socket(connection)?;
        let queue = plan.receiving().and_then(|receiving| {
            receiving
                .queues
                .iter()
                .find(|queue| {
                    queue.connection == *connection
                        && matches!(queue.source, QueueSource::WebSocket)
                })
                .cloned()
        });
        Some(one(executor, host, &store, connection, socket, queue))
    });
    join_all(holding.collect()).await;
}

/// Holds `connection`'s socket whenever this server has its lock.
async fn one(
    executor: &dyn Executor,
    host: &dyn Host,
    store: &str,
    connection: &str,
    socket: Rc<dyn Socket>,
    queue: Option<QueuePlan>,
) {
    let key = jadpo_std::websocket::lock_key(connection);
    loop {
        let Some(database) = host.database(store) else {
            return;
        };
        let held = match race(host.stopping(), database.hold(key)).await {
            First::Left(()) => return,
            First::Right(Ok(Some(held))) => Some(held),
            First::Right(Ok(None) | Err(_)) => None,
        };
        if let Some(held) = held {
            let stopped = race(
                host.stopping(),
                holding(executor, host, connection, &*socket, queue.as_ref(), &*held),
            )
            .await;
            socket.release();
            if matches!(stopped, First::Left(())) {
                return;
            }
        }
        if let First::Left(()) = race(
            host.stopping(),
            host.sleep(jadpo_std::websocket::LOCK_CHECK_MS),
        )
        .await
        {
            return;
        }
    }
}

/// What the holder does while `held` lasts: reads the socket, and sends
/// what is due through it. Finishes once the lock is lost.
async fn holding(
    executor: &dyn Executor,
    host: &dyn Host,
    connection: &str,
    socket: &dyn Socket,
    queue: Option<&QueuePlan>,
    held: &dyn crate::HeldLock,
) {
    let reading = async {
        loop {
            let heard = match socket.heard().await {
                Heard::Opened => {
                    logged(host, "websocket.connected", connection, None);
                    continue;
                }
                Heard::Closed { why, misconfigured } => {
                    let code = if misconfigured {
                        "misconfigured"
                    } else {
                        "unavailable"
                    };
                    logged(host, "websocket.closed", connection, Some((code, why)));
                    continue;
                }
                heard => heard,
            };
            let Some(queue) = queue else {
                continue;
            };
            keep(executor, host, queue, heard).await;
        }
    };
    let sending = async {
        let every = jadpo_std::websocket::LOCK_CHECK_MS / jadpo_std::websocket::SEND_EVERY_MS;
        let mut seconds: u64 = 0;
        loop {
            host.sleep(jadpo_std::websocket::SEND_EVERY_MS).await;
            seconds += 1;
            if seconds.is_multiple_of(every.max(1)) && !held.still_held().await {
                return;
            }
            if socket.connected()
                && let Some(now) = host.now_ms()
            {
                crate::runner::sweep_through(executor, host, connection, now).await;
            }
        }
    };
    race(reading, sending).await;
}

/// Logs `event` for `connection`'s socket: with why, never a secret, when
/// it closed.
fn logged(host: &dyn Host, event: &str, connection: &str, closed: Option<(&str, String)>) {
    let mut fields = serde_json::Map::new();
    fields.insert("connection".into(), connection.into());
    if let Some((code, why)) = closed {
        fields.insert("code".into(), code.into());
        fields.insert("message".into(), why.into());
    }
    host.log(event, fields);
}

/// Keeps what the socket heard as `queue`'s message, then runs the
/// deliveries its event left. While the store can't take it, it is tried
/// again every second, the socket left unread, so nothing after it is
/// kept first.
async fn keep(executor: &dyn Executor, host: &dyn Host, queue: &QueuePlan, heard: Heard) {
    loop {
        let Some(now) = host.now_ms() else {
            return;
        };
        let mut ctx = system_ctx(executor, host, now);
        let taken = match &heard {
            Heard::Text(text) => take(executor, queue, &mut ctx, text).await,
            Heard::Binary(bytes) => crate::receiving::park_binary(queue, &mut ctx, bytes).await,
            Heard::Opened | Heard::Closed { .. } => return,
        };
        match taken {
            Taken::Kept(deliveries) => {
                drop(ctx);
                if !deliveries.is_empty() {
                    crate::runner::run_deferred(
                        executor,
                        host,
                        vec![crate::runner::Deferred::Deliveries(deliveries)],
                    )
                    .await;
                }
                return;
            }
            Taken::Repeat | Taken::Parked(_) => return,
            Taken::Left(_) => {
                drop(ctx);
                host.sleep(jadpo_std::websocket::SEND_EVERY_MS).await;
            }
        }
    }
}
