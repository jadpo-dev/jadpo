//! What a store sends PostgreSQL, seen on its way: a [`Wire`] is the
//! native host's transport with each connection's messages noted, for a
//! test to say how many round trips something took and which statements were
//! named.

use std::cell::{Cell, RefCell};
use std::io;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};

use jadpo_drivers::{Endpoint, Stream, Transport};
use jadpo_host_native::NativeTransport;
use jadpo_runtime::LocalFuture;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// A message a store sent about a statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sent {
    /// `Parse`: the name it gives the statement, empty for none, and its
    /// SQL.
    Parse(String, String),
    /// `Bind`: the name of the statement it runs.
    Bind(String),
    /// `Close`: the name of the statement it lets go of.
    Close(String),
    /// `Query`: SQL sent whole.
    Query(String),
}

/// What passed over a [`Wire`].
#[derive(Debug, Default)]
pub struct Seen {
    sent: RefCell<Vec<Sent>>,
    trips: Cell<usize>,
}

impl Seen {
    /// What was sent since this was last asked.
    pub fn sent(&self) -> Vec<Sent> {
        self.sent.take()
    }

    /// How many round trips were begun since this was last asked: times
    /// something was sent once the server had answered what was before it.
    pub fn trips(&self) -> usize {
        self.trips.take()
    }
}

/// Whom a [`Wire`] says it reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reaches {
    /// The server itself.
    Server,
    /// The platform's own pooler, as a Worker's Hyperdrive binding is.
    Hyperdrive,
    /// A pooler that doesn't say so. As every pooler must, it gives each
    /// client a cancel key of its own making, not the server's.
    Pooler,
}

/// A native transport whose connections' messages are noted.
#[derive(Debug)]
pub struct Wire {
    seen: Rc<Seen>,
    reaches: Reaches,
}

impl Wire {
    /// A store for `url` over a wire that reaches `reaches`, and what is
    /// seen on it.
    pub fn store(
        url: &str,
        reaches: Reaches,
    ) -> Result<(jadpo_host_native::Postgres, Rc<Seen>), jadpo_runtime::StoreError> {
        let seen = Rc::new(Seen::default());
        let wire = Wire {
            seen: Rc::clone(&seen),
            reaches,
        };
        Ok((jadpo_host_native::Postgres::new(url, Rc::new(wire))?, seen))
    }
}

impl Transport for Wire {
    fn connect(&self, endpoint: &Endpoint) -> LocalFuture<'_, io::Result<Box<dyn Stream>>> {
        let endpoint = endpoint.clone();
        Box::pin(async move {
            Ok(Box::new(Tapped {
                inner: NativeTransport.connect(&endpoint).await?,
                seen: Rc::clone(&self.seen),
                started: false,
                sending: Vec::new(),
                answered: true,
                rekeying: (self.reaches == Reaches::Pooler).then(Rekeying::default),
            }) as Box<dyn Stream>)
        })
    }

    fn is_pooler(&self, _endpoint: &Endpoint) -> bool {
        self.reaches == Reaches::Hyperdrive
    }

    fn spawn(&self, task: LocalFuture<'static, ()>) {
        NativeTransport.spawn(task);
    }

    fn sleep(&self, millis: u64) -> LocalFuture<'_, ()> {
        NativeTransport.sleep(millis)
    }
}

/// A connection's stream with what passes over it noted.
struct Tapped {
    inner: Box<dyn Stream>,
    seen: Rc<Seen>,
    /// Whether the startup message, which has no type, has gone.
    started: bool,
    /// A message not all of which has gone yet.
    sending: Vec<u8>,
    /// Whether anything came back since the last was sent.
    answered: bool,
    rekeying: Option<Rekeying>,
}

impl Tapped {
    fn sent(&mut self, bytes: &[u8]) {
        if self.answered && !bytes.is_empty() {
            self.answered = false;
            self.seen.trips.set(self.seen.trips.get() + 1);
        }
        self.sending.extend_from_slice(bytes);
        loop {
            let kind = usize::from(self.started);
            let Some(length) = self.sending.get(kind..kind + 4) else {
                return;
            };
            let length = u32::from_be_bytes(length.try_into().expect("four bytes")) as usize;
            if self.sending.len() < kind + length {
                return;
            }
            let message: Vec<u8> = self.sending.drain(..kind + length).collect();
            if self.started {
                self.seen.sent.borrow_mut().extend(noted(&message));
            }
            self.started = true;
        }
    }
}

/// What a whole message says of a statement.
fn noted(message: &[u8]) -> Option<Sent> {
    let mut texts = message.get(5..)?.split(|byte| *byte == 0);
    let mut text = || String::from_utf8_lossy(texts.next().unwrap_or_default()).into_owned();
    match message.first()? {
        b'P' => Some(Sent::Parse(text(), text())),
        b'Q' => Some(Sent::Query(text())),
        // Its portal's name comes first.
        b'B' => {
            text();
            Some(Sent::Bind(text()))
        }
        b'C' => Some(Sent::Close(text().trim_start_matches('S').to_string())),
        _ => None,
    }
}

/// Changes the process a server gives in `BackendKeyData` to another, byte
/// by byte, since a read may end anywhere.
#[derive(Default)]
struct Rekeying {
    head: Vec<u8>,
    /// How much of the message is still to come, once its head has.
    left: usize,
    done: bool,
}

impl Rekeying {
    fn heard(&mut self, bytes: &mut [u8]) {
        for byte in bytes {
            if self.done {
                return;
            }
            if self.left == 0 {
                self.head.push(*byte);
                if let [_, length @ ..] = self.head.as_slice()
                    && let Ok(length) = <[u8; 4]>::try_from(length)
                {
                    self.left = u32::from_be_bytes(length) as usize - 4;
                    if self.left == 0 {
                        self.head.clear();
                    }
                }
                continue;
            }
            // The process is the first four of the body's eight bytes.
            if self.head.first() == Some(&b'K') && self.left == 5 {
                *byte ^= 1;
                self.done = true;
            }
            self.left -= 1;
            if self.left == 0 {
                self.head.clear();
            }
        }
    }
}

impl AsyncRead for Tapped {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let polled = Pin::new(&mut self.inner).poll_read(cx, buf);
        let heard = &mut buf.filled_mut()[before..];
        if !heard.is_empty() {
            self.answered = true;
            if let Some(rekeying) = &mut self.rekeying {
                rekeying.heard(heard);
            }
        }
        polled
    }
}

impl AsyncWrite for Tapped {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let polled = Pin::new(&mut self.inner).poll_write(cx, bytes);
        if let Poll::Ready(Ok(count)) = &polled {
            self.sent(&bytes[..*count]);
        }
        polled
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
