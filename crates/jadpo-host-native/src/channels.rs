//! A worker's channels (area 7, "Where it runs"; chunk WS2): what each of
//! its sockets hears. An action sends a channel's message with
//! PostgreSQL's `NOTIFY` in its own transaction, so every server of the
//! deployable hears it once the action commits; a worker with a socket
//! that hears a channel listens on each store an action sends from, on a
//! connection of its own, and passes each message to its sockets for the
//! message's channel and key. A message too long for `NOTIFY` is read from
//! the row the notification names.
//!
//! A message sent while a listening connection was being opened again
//! isn't sent again, so when one ends each socket hearing a channel closes
//! with 1013 `messages_missed`, and none opens until the worker listens
//! again: its client reconnects, and reads what it missed from the app's
//! records (area 7, "When the server stops hearing channels").

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use jadpo_runtime::{Database, SqlValue};
use jadpo_std::channel::{NOTIFY_CHANNEL, Notice, NoticeBody};
use tokio::sync::Notify;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::http::Served;

/// How long a worker waits before listening again on a store whose
/// connection ended or couldn't be opened.
const LISTEN_AGAIN: Duration = Duration::from_secs(1);

/// How long a socket's upgrade waits for its worker to listen again before
/// it is refused with 503.
const LISTENING_WAIT: Duration = Duration::from_secs(5);

/// What reads a message kept as a row, by the notification's id.
const READ_KEPT: &str = "SELECT frame FROM jadpo_channel_messages WHERE id::text = $1";

/// A worker's sockets, by the channel and key each hears, and the stores
/// it listens on.
#[derive(Debug, Default)]
pub(crate) struct Hub {
    state: RefCell<State>,
    /// Told each time a store is listened on.
    listens: Notify,
}

/// The sockets hearing one channel at one key, each by its number.
type Hearers = Vec<(u64, UnboundedSender<String>)>;

#[derive(Debug, Default)]
struct State {
    hearers: BTreeMap<(String, String), Hearers>,
    /// Whether each store it listens on is being heard now.
    listening: BTreeMap<String, bool>,
    next: u64,
}

/// What one socket hears: each frame sent to its channel at its key,
/// until it is dropped, or until a message may have been missed.
#[derive(Debug)]
pub struct Heard {
    frames: UnboundedReceiver<String>,
    hub: Weak<Hub>,
    at: (String, String),
    id: u64,
}

impl Heard {
    /// The next frame, as the client is sent it; `None` once a message
    /// after it may have been missed.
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
    /// While one of them isn't being heard, it ends at once.
    pub(crate) fn hear(
        self: &Rc<Hub>,
        host: &Rc<dyn Served>,
        stores: &[String],
        channel: &str,
        key: &str,
    ) -> Heard {
        self.listen(host, stores);
        let (sender, frames) = unbounded_channel();
        let at = (channel.to_string(), key.to_string());
        let mut state = self.state.borrow_mut();
        state.next += 1;
        let id = state.next;
        if state.listening.values().all(|heard| *heard) {
            state
                .hearers
                .entry(at.clone())
                .or_default()
                .push((id, sender));
        }
        drop(state);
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
            let known = self.state.borrow().listening.contains_key(store);
            if !known {
                self.heard(store, false);
                tokio::task::spawn_local(listen(
                    Rc::downgrade(self),
                    Rc::clone(host),
                    store.clone(),
                ));
            }
        }
    }

    /// Whether every store it listens on is being heard, waiting up to
    /// [`LISTENING_WAIT`] until each is.
    pub(crate) async fn listening(&self) -> bool {
        let all = async {
            loop {
                let listens = self.listens.notified();
                if self.state.borrow().listening.values().all(|heard| *heard) {
                    return;
                }
                listens.await;
            }
        };
        tokio::time::timeout(LISTENING_WAIT, all).await.is_ok()
    }

    /// Notes whether `store` is being heard. Once it isn't, what every
    /// socket hears ends, since any channel's message may be sent from it.
    fn heard(&self, store: &str, heard: bool) {
        let mut state = self.state.borrow_mut();
        state.listening.insert(store.to_string(), heard);
        if heard {
            self.listens.notify_waiters();
        } else {
            state.hearers.clear();
        }
    }

    /// Ends what each socket hearing `channel` at `key` hears: a message
    /// sent to it couldn't be read.
    fn missed(&self, channel: &str, key: &str) {
        let at = (channel.to_string(), key.to_string());
        self.state.borrow_mut().hearers.remove(&at);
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
/// connection again whenever it ends. Each time it stops being heard is
/// logged once, as `channels.listen_failed`.
async fn listen(hub: Weak<Hub>, host: Rc<dyn Served>, store: String) {
    let mut logged = false;
    loop {
        let Some(open) = hub.upgrade() else {
            return;
        };
        let Some(database) = host.native().postgres_store(&store) else {
            // A store that isn't PostgreSQL has no `NOTIFY` to hear.
            open.heard(&store, true);
            return;
        };
        drop(open);
        if let Ok(listening) = database.listen(NOTIFY_CHANNEL).await {
            let Some(open) = hub.upgrade() else {
                return;
            };
            open.heard(&store, true);
            drop(open);
            logged = false;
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
                match frame {
                    Some(frame) => hub.pass(&notice.channel, &notice.key, &frame),
                    None => hub.missed(&notice.channel, &notice.key),
                }
            }
            let Some(open) = hub.upgrade() else {
                return;
            };
            open.heard(&store, false);
        }
        if !logged {
            logged = true;
            let mut fields = serde_json::Map::new();
            fields.insert("connection".to_string(), store.as_str().into());
            host.log("channels.listen_failed", fields);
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
