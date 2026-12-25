//! A worker's channels (area 7, "Where it runs"; chunk WS2): what each of
//! its sockets hears. An action sends a channel's message with
//! PostgreSQL's `NOTIFY` in its own transaction, so every server of the
//! deployable hears it once the action commits; a worker with a socket
//! that hears a channel listens on each store an action sends from, on a
//! connection of its own, and passes each message to its sockets for the
//! message's channel and key. A message too long for `NOTIFY` is read from
//! the row the notification names.
//!
//! A message sent while no server listened, or while a listening
//! connection was being opened again, isn't sent again: a device reads
//! what it missed from the app's records (area 7, "Deploys and restarts").

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::{Rc, Weak};
use std::time::Duration;

use jadpo_runtime::{Database, SqlValue};
use jadpo_std::channel::{NOTIFY_CHANNEL, Notice, NoticeBody};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::http::Served;

/// How long a worker waits before listening again on a store whose
/// connection ended or couldn't be opened.
const LISTEN_AGAIN: Duration = Duration::from_secs(1);

/// What reads a message kept as a row, by the notification's id.
const READ_KEPT: &str = "SELECT frame FROM jadpo_channel_messages WHERE id::text = $1";

/// A worker's sockets, by the channel and key each hears, and the stores
/// it listens on.
#[derive(Debug, Default)]
pub(crate) struct Hub {
    state: RefCell<State>,
}

/// The sockets hearing one channel at one key, each by its number.
type Hearers = Vec<(u64, UnboundedSender<String>)>;

#[derive(Debug, Default)]
struct State {
    hearers: BTreeMap<(String, String), Hearers>,
    listening: BTreeSet<String>,
    next: u64,
}

/// What one socket hears: each frame sent to its channel at its key,
/// until it is dropped.
#[derive(Debug)]
pub struct Heard {
    frames: UnboundedReceiver<String>,
    hub: Weak<Hub>,
    at: (String, String),
    id: u64,
}

impl Heard {
    /// The next frame, as the client is sent it.
    pub(crate) fn poll_frame(
        &mut self,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<String>> {
        self.frames.poll_recv(cx)
    }
}

impl Drop for Heard {
    fn drop(&mut self) {
        let Some(hub) = self.hub.upgrade() else {
            return;
        };
        let mut state = hub.state.borrow_mut();
        if let Some(hearers) = state.hearers.get_mut(&self.at) {
            hearers.retain(|(id, _)| *id != self.id);
            if hearers.is_empty() {
                state.hearers.remove(&self.at);
            }
        }
    }
}

impl Hub {
    /// A socket hearing `channel` at `key`, its domain and name and a key
    /// as text, empty for a channel without one; the worker listens on
    /// each of `stores` from now on, through `host`'s PostgreSQL stores.
    pub(crate) fn hear(
        self: &Rc<Hub>,
        host: &Rc<dyn Served>,
        stores: &[String],
        channel: &str,
        key: &str,
    ) -> Heard {
        let (sender, frames) = unbounded_channel();
        let at = (channel.to_string(), key.to_string());
        let mut state = self.state.borrow_mut();
        state.next += 1;
        let id = state.next;
        state
            .hearers
            .entry(at.clone())
            .or_default()
            .push((id, sender));
        drop(state);
        self.listen(host, stores);
        Heard {
            frames,
            hub: Rc::downgrade(self),
            at,
            id,
        }
    }

    /// Listens on each of `stores` it doesn't listen on yet.
    pub(crate) fn listen(self: &Rc<Hub>, host: &Rc<dyn Served>, stores: &[String]) {
        for store in stores {
            if self.state.borrow_mut().listening.insert(store.clone()) {
                tokio::task::spawn_local(listen(
                    Rc::downgrade(self),
                    Rc::clone(host),
                    store.clone(),
                ));
            }
        }
    }

    /// `frame` to every socket hearing `channel` at `key`.
    fn pass(&self, channel: &str, key: &str, frame: &str) {
        let state = self.state.borrow();
        let at = (channel.to_string(), key.to_string());
        for (_, sender) in state.hearers.get(&at).into_iter().flatten() {
            let _ = sender.send(frame.to_string());
        }
    }
}

/// Listens on `store` for as long as the worker runs, opening its
/// connection again whenever it ends.
async fn listen(hub: Weak<Hub>, host: Rc<dyn Served>, store: String) {
    loop {
        if hub.upgrade().is_none() {
            return;
        }
        let Some(database) = host.native().postgres_store(&store) else {
            // A store that isn't PostgreSQL has no `NOTIFY` to hear.
            return;
        };
        if let Ok(listening) = database.listen(NOTIFY_CHANNEL).await {
            while let Some(payload) = listening.next().await {
                let Some(hub) = hub.upgrade() else {
                    return;
                };
                let Some(notice) = Notice::read(&payload) else {
                    continue;
                };
                let frame = match notice.body {
                    NoticeBody::Frame(frame) => Some(frame),
                    NoticeBody::Row(id) => kept(database, &id).await,
                };
                if let Some(frame) = frame {
                    hub.pass(&notice.channel, &notice.key, &frame);
                }
            }
        }
        tokio::time::sleep(LISTEN_AGAIN).await;
    }
}

/// The frame kept as row `id`, once its notification came.
async fn kept(database: &jadpo_drivers::postgres::Postgres, id: &str) -> Option<String> {
    let rows = database
        .query_once(READ_KEPT, &[SqlValue::Text(id.to_string())])
        .await
        .ok()?;
    match rows.into_iter().next()?.into_iter().next()? {
        SqlValue::Text(frame) => Some(frame),
        _ => None,
    }
}
