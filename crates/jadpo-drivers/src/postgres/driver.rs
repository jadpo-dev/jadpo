//! [`Postgres`]: the runtime's `Database` over tokio-postgres.

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::error::Error as _;
use std::fmt;
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::rc::{Rc, Weak};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

use bytes::BytesMut;
use jadpo_runtime::{
    Database, HeldConnection, Holding, Isolation, LocalFuture, Reading, Readings, Row, SqlValue,
    StoreError, Transaction,
};
use tokio_postgres::config::Host;
use tokio_postgres::error::SqlState;
use tokio_postgres::types::{FromSql, IsNull, Kind, ToSql, Type, to_sql_checked};
use tokio_postgres::{Client, Config, NoTls, Statement};

use super::classify::{Cause, classify};
use super::extension_types::{self, Described};
use super::share::{HOLDING_MS, IDLE_FOR, MAX_OPEN, Opening, Share, Slot, Store, Turn};
use super::statements::{Naming, PLAN_FOR_VALUES, Server, Statements, WHICH_SERVER, Way};
use super::wire;
use crate::{Endpoint, Stream, Transport, Trust, within};

/// How many bytes a connection has written to its stream, counted as they
/// go ([`Counted`]).
type Written = Rc<std::cell::Cell<u64>>;

/// A connection just opened: its client, what it has written, where it is
/// told of a statement left running, and whether it may name statements.
type Opened = (Client, Written, Leaving, Naming);

/// What a transaction begins on: an idle connection, or the place for a
/// new one.
enum Got {
    Idle(Conn),
    New(Slot, Opening),
}

/// PostgreSQL's default port.
const DEFAULT_PORT: u16 = 5432;

/// Begins a transaction at `isolation`: the level is the transaction's
/// own, never the session's, since Hyperdrive pools by transaction (§2.6).
fn begin_sql(isolation: Isolation) -> &'static str {
    match isolation {
        Isolation::ReadCommitted => "BEGIN ISOLATION LEVEL READ COMMITTED",
        Isolation::RepeatableRead => "BEGIN ISOLATION LEVEL REPEATABLE READ",
    }
}

/// The `BEGIN` of a transaction at `isolation` that PostgreSQL itself keeps
/// from writing: what a `GET` runs in (area 7, "What a route runs").
fn begin_read_only_sql(isolation: Isolation) -> &'static str {
    match isolation {
        Isolation::ReadCommitted => "BEGIN ISOLATION LEVEL READ COMMITTED READ ONLY",
        Isolation::RepeatableRead => "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY",
    }
}

/// How a store's connections are secured (area 5, "PostgreSQL over TLS";
/// chunk 8.1n): its connection in `app.jadpo` decides, never its address.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Security {
    /// TLS, the server's certificate checked against the host's roots,
    /// but to this machine (a Unix socket, `localhost`, `127.0.0.1`,
    /// `::1`), which is reached without it.
    #[default]
    Roots,
    /// TLS everywhere but a Unix socket, the server's certificate checked
    /// against only these authorities, each in DER: `authority:
    /// config.<name>`.
    Authorities(Vec<Vec<u8>>),
    /// No TLS anywhere: `tls: false`.
    Plain,
}

impl Security {
    /// Whom the upgrade to `endpoint` trusts, or `None` when it is reached
    /// without TLS.
    fn trust(&self, endpoint: &Endpoint) -> Option<Trust<'_>> {
        let Endpoint::Tcp { host, .. } = endpoint else {
            // PostgreSQL offers no TLS over a Unix socket, which is this
            // machine.
            return None;
        };
        match self {
            Security::Plain => None,
            Security::Roots if jadpo_std::database_tls::is_this_machine(host) => None,
            Security::Roots => Some(Trust::Roots),
            Security::Authorities(authorities) => Some(Trust::Authorities(authorities)),
        }
    }
}

/// How long one attempt at a server may take, from opening the socket to
/// its being ready for statements, when the address sets no
/// `connect_timeout` (or sets it to 0, which libpq reads as forever).
const CONNECT_MS: u64 = 10_000;

/// How long a server has to answer the SSL request and finish the TLS
/// handshake.
const HANDSHAKE_MS: u64 = 10_000;

/// How long a connection done with keeps its place while its socket closes.
const CLOSE_MS: u64 = 5_000;

/// How long asking a server to stop a statement may take.
const STOP_MS: u64 = 5_000;

/// PostgreSQL's SSL request: its length, 8, and the code 80877103.
const SSL_REQUEST: [u8; 8] = [0, 0, 0, 8, 0x04, 0xd2, 0x16, 0x2f];

/// `stream` to `host` as TLS: PostgreSQL's SSL request, then, once the
/// server answers `S`, the host's upgrade, checking its certificate
/// against `trust` and that it names `host`. A server that offers no TLS,
/// or a certificate the check refuses, is a fault naming the server, never
/// a store that is down for now, since trying again changes nothing; a
/// connection that broke off is unavailable.
async fn secured(
    transport: &dyn Transport,
    mut stream: Box<dyn Stream>,
    host: &str,
    trust: Trust<'_>,
) -> Result<Box<dyn Stream>, StoreError> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let asked = within(transport, HANDSHAKE_MS, async {
        stream.write_all(&SSL_REQUEST).await?;
        stream.flush().await?;
        // One byte, so nothing the server sends past it is read as
        // anything but TLS.
        let mut answer = [0u8; 1];
        stream.read_exact(&mut answer).await?;
        let [byte] = answer;
        Ok::<u8, std::io::Error>(byte)
    })
    .await;
    match asked {
        Some(Ok(b'S')) => {}
        Some(Ok(_)) => {
            return Err(StoreError::Fault(format!(
                "the database server at `{host}` offers no TLS, and a database elsewhere than this machine is reached only over TLS unless its connection in `app.jadpo` says `tls: false`"
            )));
        }
        Some(Err(_)) | None => return Err(StoreError::Unavailable),
    }
    use std::io::ErrorKind;
    match within(
        transport,
        HANDSHAKE_MS,
        transport.upgrade(stream, host, trust),
    )
    .await
    {
        Some(Ok(secure)) => Ok(secure),
        Some(Err(error))
            if matches!(
                error.kind(),
                ErrorKind::InvalidData | ErrorKind::InvalidInput | ErrorKind::Unsupported
            ) =>
        {
            Err(failed_check(host, trust, &error))
        }
        Some(Err(_)) | None => Err(StoreError::Unavailable),
    }
}

/// The fault a certificate check that failed is: the server named, and
/// whom it was checked against, since trying again changes nothing.
fn failed_check(host: &str, trust: Trust<'_>, error: &std::io::Error) -> StoreError {
    let whom = match trust {
        Trust::Roots => "the public authorities Jadpo trusts",
        Trust::Authorities(_) => "the authority its connection's `authority:` names",
    };
    StoreError::Fault(format!(
        "the database server at `{host}` failed the certificate check against {whom}: {error}"
    ))
}

/// A stream just upgraded to TLS, keeping the certificate check its first
/// read or write failed, if one did: Workers opens an upgraded socket at
/// once and checks the server's certificate as the first bytes go out,
/// saying so only then (chunk 8.2i), where a native host's upgrade has
/// already refused it.
struct Checked {
    inner: Box<dyn Stream>,
    /// Whether anything has gone through, after which a failure is the
    /// connection's.
    through: bool,
    refused: Rc<RefCell<Option<std::io::Error>>>,
}

impl Checked {
    fn note<T>(
        &mut self,
        polled: Poll<std::io::Result<T>>,
        moved: impl Fn(&T) -> bool,
    ) -> Poll<std::io::Result<T>> {
        match &polled {
            Poll::Ready(Ok(done)) if moved(done) => self.through = true,
            Poll::Ready(Err(error))
                if !self.through && error.kind() == std::io::ErrorKind::InvalidData =>
            {
                *self.refused.borrow_mut() =
                    Some(std::io::Error::new(error.kind(), error.to_string()));
            }
            _ => {}
        }
        polled
    }
}

impl tokio::io::AsyncRead for Checked {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let polled = std::pin::Pin::new(&mut self.inner).poll_read(cx, buf);
        let read = buf.filled().len() > before;
        self.note(polled, |_| read)
    }
}

impl tokio::io::AsyncWrite for Checked {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        bytes: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let polled = std::pin::Pin::new(&mut self.inner).poll_write(cx, bytes);
        self.note(polled, |written| *written > 0)
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        let polled = std::pin::Pin::new(&mut self.inner).poll_flush(cx);
        self.note(polled, |()| false)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// What a store's transactions share: where it connects and the
/// connections it keeps.
struct Pool {
    config: Config,
    endpoints: Vec<Endpoint>,
    security: Security,
    transport: Rc<dyn Transport>,
    /// How long one attempt at an endpoint may take: the address's
    /// `connect_timeout`, or [`CONNECT_MS`].
    connect_ms: u64,
    /// The one idle longest first.
    idle: RefCell<Vec<Conn>>,
    /// How long one is idle before it is closed: [`IDLE_FOR`], but in a
    /// test.
    idle_for: std::cell::Cell<Duration>,
    /// Whether a task is waiting to close those idle for that long.
    closing_idle: std::cell::Cell<bool>,
    /// How many connections it has open for transactions and statements.
    open: Rc<std::cell::Cell<usize>>,
    /// How many it is opening that PostgreSQL may not have accepted yet.
    opening: Rc<std::cell::Cell<usize>>,
    /// What it draws on for them, with the worker's other stores when they
    /// share one (chunk 9.8).
    share: Share,
    /// The name of each extension's type its columns have had, by number.
    type_names: RefCell<HashMap<u32, String>>,
    /// How many times a change to the schema has been met that a prepared
    /// statement can't follow. A connection forgets what it prepared
    /// before the latest.
    changes: std::cell::Cell<u64>,
    /// A statement prepared on a connection wasn't there: something shares
    /// or clears its sessions, so none names a statement again.
    unnamed: std::cell::Cell<bool>,
}

impl Pool {
    /// Opens a connection, trying each endpoint in turn, over TLS where
    /// its security says to; the platform's own pooler (Hyperdrive, on
    /// Workers) without, since the pooler uses TLS to the database (chunk
    /// 8.2i).
    ///
    /// Its place in the share, `slot`, is kept until its socket has closed.
    async fn connect(&self, slot: Option<&Slot>) -> Result<Opened, StoreError> {
        // One nothing waited to open is counted all the same, so that others
        // wait for it.
        let opening = self.share.begin_opening(&self.opening);
        self.connect_hearing(slot, &opening, None).await
    }

    /// [`Pool::connect`], the connection's notifications given to
    /// `notified` when there are any to hear (chunk WS2).
    async fn connect_hearing(
        &self,
        slot: Option<&Slot>,
        opening: &Opening,
        notified: Option<&Rc<RefCell<Notified>>>,
    ) -> Result<Opened, StoreError> {
        let mut last = StoreError::Unavailable;
        for endpoint in &self.endpoints {
            // Each attempt within the address's `connect_timeout`, or ten
            // seconds, from opening the socket to the server being ready,
            // so a server that never answers is the next one's turn
            // (chunk 8.4d).
            let attempt = self.connect_to(endpoint, slot.cloned(), opening, notified.cloned());
            match within(&*self.transport, self.connect_ms, attempt).await {
                Some(Ok(connected)) => return Ok(connected),
                Some(Err(Attempt::Next(error))) => last = error,
                Some(Err(Attempt::Stop(error))) => return Err(error),
                None => last = StoreError::Unavailable,
            }
        }
        Err(last)
    }

    /// A stream to `endpoint`, over TLS where its security says to, with whom
    /// that TLS trusts; `refused` keeps a check that fails only later.
    async fn open(
        &self,
        endpoint: &Endpoint,
        refused: &Rc<RefCell<Option<std::io::Error>>>,
    ) -> Result<(Box<dyn Stream>, Option<Trust<'_>>), Attempt> {
        let Ok(stream) = self.transport.connect(endpoint).await else {
            return Err(Attempt::Next(StoreError::Unavailable));
        };
        let trust = if self.transport.is_pooler(endpoint) {
            None
        } else {
            self.security.trust(endpoint)
        };
        let (Some(trust), Endpoint::Tcp { host, .. }) = (trust, endpoint) else {
            return Ok((stream, trust));
        };
        match secured(&*self.transport, stream, host, trust).await {
            Ok(inner) => Ok((
                Box::new(Checked {
                    inner,
                    through: false,
                    refused: Rc::clone(refused),
                }),
                Some(trust),
            )),
            Err(StoreError::Unavailable) => Err(Attempt::Next(StoreError::Unavailable)),
            Err(refused) => Err(Attempt::Stop(refused)),
        }
    }

    /// One attempt at `endpoint`.
    async fn connect_to(
        &self,
        endpoint: &Endpoint,
        slot: Option<Slot>,
        opening: &Opening,
        notified: Option<Rc<RefCell<Notified>>>,
    ) -> Result<Opened, Attempt> {
        // On Workers every connection is another request's soon, and there
        // is no clock to read.
        let direct = !cfg!(target_family = "wasm") && !self.transport.is_pooler(endpoint);
        let opened = direct.then(Instant::now);
        // A check Workers reports at the first write over TLS.
        let refused = Rc::new(RefCell::new(None));
        let (stream, trust) = self.open(endpoint, &refused).await?;
        if trust.is_some() {
            // It answered to begin TLS. Signing in takes round trips more,
            // which nothing need wait for.
            opening.accepted();
        }
        let written = Written::default();
        let described = Described::default();
        let process = described.process();
        let in_transaction = described.in_transaction();
        let stream = Counted {
            inner: stream,
            written: Rc::clone(&written),
            described,
            to_end: slot.is_some() && self.share.of_total(),
        };
        let connected = self.config.connect_raw(stream, NoTls).await;
        if let (Err(_), Some(error), Some(trust), Endpoint::Tcp { host, .. }) =
            (&connected, refused.borrow_mut().take(), trust, endpoint)
        {
            return Err(Attempt::Stop(failed_check(host, trust, &error)));
        }
        match connected {
            Ok((client, mut connection)) => {
                let left = Rc::new(Left::default());
                let (told, endpoint) = (Rc::clone(&left), endpoint.clone());
                // Elsewhere than in a server's total, a place goes back
                // with its connection.
                let slot = slot.filter(|_| self.share.of_total());
                let transport = Rc::clone(&self.transport);
                self.transport.spawn(Box::pin(async move {
                    let connection = async {
                        let Some(notified) = notified else {
                            // The connection ends when its client is
                            // dropped or the server goes; either way its
                            // client sees it.
                            let _ = connection.await;
                            return;
                        };
                        // A connection that listens hands on each
                        // notification as it comes (chunk WS2).
                        loop {
                            let message =
                                std::future::poll_fn(|cx| connection.poll_message(cx)).await;
                            match message {
                                Some(Ok(tokio_postgres::AsyncMessage::Notification(notice))) => {
                                    notified.borrow_mut().hear(notice.payload().to_string());
                                }
                                Some(Ok(_)) => {}
                                Some(Err(_)) | None => break,
                            }
                        }
                        notified.borrow_mut().end();
                    };
                    let mut connection = std::pin::pin!(connection);
                    match told.or_ended(connection.as_mut(), slot.is_some()).await {
                        Until::Ended => {}
                        Until::Stop(stop) => {
                            stop.stop(&endpoint, connection, &in_transaction).await
                        }
                        // The server counts it until it has closed, so its
                        // place waits for that, but not for a server that
                        // no longer answers.
                        Until::Left => {
                            let closed = within(&*transport, CLOSE_MS, connection.as_mut()).await;
                            drop(slot);
                            if closed.is_none() {
                                connection.await;
                            }
                        }
                    }
                }));
                let naming = match (opened, process.get()) {
                    (Some(opened), Some(process)) => Naming::Unproven(Server { process, opened }),
                    _ => Naming::Never,
                };
                Ok((client, written, Leaving(left), naming))
            }
            Err(error) => {
                let error = store_error(&error);
                if error == StoreError::Unavailable {
                    Err(Attempt::Next(error))
                } else {
                    Err(Attempt::Stop(error))
                }
            }
        }
    }

    /// An idle connection, or a place for a new one, once the share has one
    /// for work that has `held` open already.
    async fn next(&self, held: usize) -> Got {
        loop {
            let mut again = None;
            let turn = std::future::poll_fn(|cx| {
                match self.share.turn(self, held) {
                    Turn::Idle => {
                        if let Some(conn) = self.idle.borrow_mut().pop() {
                            return Poll::Ready(Some(Got::Idle(conn)));
                        }
                    }
                    Turn::Open => {
                        let opening = self.share.begin_opening(&self.opening);
                        let slot = self.share.place(&self.open);
                        return Poll::Ready(Some(Got::New(slot, opening)));
                    }
                    Turn::Wait(Some(after)) if again.is_none() => {
                        again = Some(after);
                        return Poll::Ready(None);
                    }
                    Turn::Wait(_) => {}
                }
                self.share.wait(cx.waker());
                Poll::Pending
            });
            if let Some(got) = turn.await {
                return got;
            }
            let after = again.unwrap_or_default().as_millis();
            let after = u64::try_from(after).unwrap_or(u64::MAX).saturating_add(1);
            // Until one goes idle or closes, or another store's has been
            // idle for long enough to take its place.
            let mut asked = false;
            let woken = std::future::poll_fn(|cx| {
                if std::mem::replace(&mut asked, true) {
                    return Poll::Ready(());
                }
                self.share.wait(cx.waker());
                Poll::Pending
            });
            within(&*self.transport, after, woken).await;
        }
    }

    /// A connection to run on: an idle one, which may have been closed by
    /// the server since (`reused`), or a new one. When the share has none
    /// for work that has `held`, it waits for one to end; work that has one
    /// already waits [`HOLDING_MS`] at the most.
    async fn take(&self, held: &Holding) -> Result<Conn, StoreError> {
        self.share.check(held)?;
        loop {
            let next = self.next(held.open());
            let got = if held.open() == 0 {
                next.await
            } else {
                match within(&*self.transport, HOLDING_MS, next).await {
                    Some(got) => got,
                    None => return Err(StoreError::Unavailable),
                }
            };
            match got {
                Got::Idle(mut conn) => {
                    if conn.client.is_closed() {
                        continue;
                    }
                    conn.reused = true;
                    if self.unnamed.get() {
                        conn.name_none();
                    } else if conn.changes != self.changes.get() {
                        conn.statements.borrow_mut().clear();
                    }
                    conn.changes = self.changes.get();
                    return Ok(conn);
                }
                Got::New(slot, opening) => {
                    let opened = self.connect_hearing(Some(&slot), &opening, None).await;
                    drop(opening);
                    let (client, written, left, naming) = opened?;
                    let naming = if self.unnamed.get() {
                        Naming::Never
                    } else {
                        naming
                    };
                    return Ok(Conn {
                        client,
                        written,
                        left,
                        slot,
                        reused: false,
                        idle_since: None,
                        naming: std::cell::Cell::new(naming),
                        statements: RefCell::default(),
                        changes: self.changes.get(),
                    });
                }
            }
        }
    }

    /// A place for a connection that stays open while the worker runs,
    /// outside those transactions draw on.
    async fn stand(&self) -> Slot {
        std::future::poll_fn(|cx| match self.share.stand() {
            Some(slot) => Poll::Ready(slot),
            None => {
                self.share.wait(cx.waker());
                Poll::Pending
            }
        })
        .await
    }

    /// Keeps a connection for the next transaction, if it is still sound.
    fn give_back(self: &Rc<Self>, mut conn: Conn) {
        if conn.client.is_closed() {
            return;
        }
        let of_total = self.share.of_total();
        if of_total {
            conn.idle_since = Some(Instant::now());
        }
        self.idle.borrow_mut().push(conn);
        if of_total && self.idle() > 1 && !self.closing_idle.replace(true) {
            self.close_when_idle();
        }
        self.share.wake();
    }

    /// Closes each connection once it has been idle for long enough, until
    /// one is left idle. It keeps nothing of the store, which may go first.
    fn close_when_idle(self: &Rc<Self>) {
        let store = Rc::downgrade(self);
        let transport = Rc::clone(&self.transport);
        let mut after = self.idle_for.get();
        self.transport.spawn(Box::pin(async move {
            loop {
                let millis = u64::try_from(after.as_millis()).unwrap_or(u64::MAX);
                transport.sleep(millis.saturating_add(1)).await;
                let Some(store) = store.upgrade() else {
                    return;
                };
                let Some(next) = store.close_idle() else {
                    store.closing_idle.set(false);
                    return;
                };
                after = next;
            }
        }));
    }

    /// Closes those that have been idle for long enough, but for the last,
    /// which the next work after a quiet spell runs on: how long until the
    /// next has been, if there is one to close.
    fn close_idle(&self) -> Option<Duration> {
        loop {
            if self.idle() <= 1 {
                return None;
            }
            let left = self.idle_for.get().checked_sub(self.longest_idle()?);
            match left.filter(|left| !left.is_zero()) {
                Some(left) => return Some(left),
                None => self.close_longest_idle(),
            }
        }
    }

    /// Notes why `conn`'s prepared statement couldn't run, so that it isn't
    /// met again: here, or on the store's other connections, which prepared
    /// theirs before the same change.
    fn outdated(&self, conn: &Conn, why: &Outdated) {
        match why {
            Outdated::Changed => {
                self.changes.set(self.changes.get() + 1);
                conn.statements.borrow_mut().clear();
            }
            Outdated::Missing => {
                self.unnamed.set(true);
                conn.name_none();
            }
        }
    }
}

impl Store for Pool {
    fn open(&self) -> usize {
        self.open.get()
    }

    fn opening(&self) -> usize {
        self.opening.get()
    }

    fn idle(&self) -> usize {
        self.idle.borrow().len()
    }

    fn longest_idle(&self) -> Option<Duration> {
        let since = self.idle.borrow().first()?.idle_since?;
        Some(since.elapsed())
    }

    fn close_longest_idle(&self) {
        let mut idle = self.idle.borrow_mut();
        // The latest used is the first used again, so the first is the one
        // that has been idle longest.
        let first = (!idle.is_empty()).then(|| idle.remove(0));
        drop(idle);
        drop(first);
    }
}

/// How one attempt at an endpoint ended, when it didn't connect: the next
/// endpoint's turn, or an answer that trying another doesn't change.
enum Attempt {
    Next(StoreError),
    Stop(StoreError),
}

/// A connection's stream, counting the bytes written to it: once any of a
/// statement's have gone, the server may have run it.
struct Counted {
    inner: Box<dyn Stream>,
    written: Written,
    described: Described,
    /// Whether closing it waits until the server has closed its side too.
    /// PostgreSQL counts a session until its process ends, which is when
    /// that happens, so a place in a server's total can't go back before.
    to_end: bool,
}

impl tokio::io::AsyncRead for Counted {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = &mut *self;
        loop {
            let ready = this.described.ready();
            if !ready.is_empty() {
                let count = ready.len().min(buf.remaining());
                buf.put_slice(ready.get(..count).unwrap_or_default());
                this.described.gave(count);
                return Poll::Ready(Ok(()));
            }
            let before = buf.filled().len();
            match std::pin::Pin::new(&mut this.inner).poll_read(cx, buf) {
                Poll::Ready(Ok(())) => {}
                other => return other,
            }
            let Some(read) = buf
                .filled_mut()
                .get_mut(before..)
                .filter(|read| !read.is_empty())
            else {
                // The stream ended.
                this.described.finish();
                if this.described.ready().is_empty() {
                    return Poll::Ready(Ok(()));
                }
                continue;
            };
            let passed = this.described.scan(read);
            buf.set_filled(before + passed);
            if passed > 0 {
                return Poll::Ready(Ok(()));
            }
        }
    }
}

impl tokio::io::AsyncWrite for Counted {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        bytes: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let polled = std::pin::Pin::new(&mut self.inner).poll_write(cx, bytes);
        if let Poll::Ready(Ok(written)) = &polled {
            let total = self.written.get().saturating_add(*written as u64);
            self.written.set(total);
        }
        polled
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        std::task::ready!(std::pin::Pin::new(&mut self.inner).poll_shutdown(cx)?);
        // Whatever the server had yet to send is read past.
        let mut past = [0u8; 256];
        while self.to_end {
            let mut past = tokio::io::ReadBuf::new(&mut past);
            let read =
                tokio::io::AsyncRead::poll_read(std::pin::Pin::new(&mut self.inner), cx, &mut past);
            // An error is its end as well: a server may reset the connection.
            if std::task::ready!(read).is_err() || past.filled().is_empty() {
                break;
            }
        }
        Poll::Ready(Ok(()))
    }
}

/// One connection, taken from the pool or kept in it between transactions.
struct Conn {
    /// Before its statements, so that they are dropped with it gone and
    /// send no `Close` for each.
    client: Client,
    /// What it has written, so a statement is sent again only when none of
    /// it went.
    written: Written,
    /// Where it is told of a statement its caller left running.
    left: Leaving,
    /// Its place in the share.
    slot: Slot,
    /// It was idle, so the server may have closed it meanwhile: a first
    /// round trip that finds it gone is sent again on another.
    reused: bool,
    /// Since when it has been idle, where a server's total is shared.
    idle_since: Option<Instant>,
    /// Whether it names the statements it uses again.
    naming: std::cell::Cell<Naming>,
    statements: RefCell<Statements<Statement>>,
    /// The pool's count of schema changes when it last looked.
    changes: u64,
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.slot.closing();
    }
}

impl Conn {
    /// Names no statement from now on.
    fn name_none(&self) {
        self.naming.set(Naming::Never);
        self.statements.borrow_mut().clear();
    }

    /// What a connection sends before a transaction or a statement outside
    /// one, in the same round trip, on its way to naming statements: on its
    /// first, a question that tells whether its session is its own, and on
    /// its second, how to plan what it names. A connection is any pooler's
    /// until proven otherwise, and what fails here only leaves its
    /// statements unnamed.
    async fn settle(&self) {
        match self.naming.get() {
            Naming::Unproven(server) => {
                let asked = self.client.query_typed(WHICH_SERVER, &[]).await;
                let proven = asked.is_ok_and(|rows| {
                    let [row] = rows.as_slice() else {
                        return false;
                    };
                    match (row.try_get(0), row.try_get(1)) {
                        (Ok(process), Ok(age)) => server.is(process, age, Instant::now()),
                        _ => false,
                    }
                });
                self.naming.set(if proven {
                    Naming::Proven
                } else {
                    Naming::Never
                });
            }
            Naming::Proven => {
                // What follows in this round trip may be prepared already:
                // the setting is there before it runs by name.
                self.naming.set(Naming::Named);
                if self.client.batch_execute(PLAN_FOR_VALUES).await.is_err() {
                    self.name_none();
                }
            }
            Naming::Never | Naming::Named => {}
        }
    }
}

/// Runs `a` and `b` together, `a` polled first, until both finish: what
/// sends a transaction's `BEGIN` and its first statement in one round
/// trip, since each sends its messages when first polled and the
/// connection writes them out together.
async fn both<A: Future, B: Future>(a: A, b: B) -> (A::Output, B::Output) {
    let mut a = std::pin::pin!(a);
    let mut b = std::pin::pin!(b);
    let mut left = None;
    let mut right = None;
    std::future::poll_fn(|cx| {
        if left.is_none()
            && let Poll::Ready(value) = a.as_mut().poll(cx)
        {
            left = Some(value);
        }
        if right.is_none()
            && let Poll::Ready(value) = b.as_mut().poll(cx)
        {
            right = Some(value);
        }
        match (left.take(), right.take()) {
            (Some(a), Some(b)) => Poll::Ready((a, b)),
            (a, b) => {
                left = a;
                right = b;
                Poll::Pending
            }
        }
    })
    .await
}

/// Runs each of `all` together, polled in order, until every one finishes:
/// [`both`] for any number.
async fn all_of<T>(mut all: Vec<std::pin::Pin<Box<dyn Future<Output = T> + '_>>>) -> Vec<T> {
    let mut done: Vec<Option<T>> = all.iter().map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut waiting = false;
        for (one, done) in all.iter_mut().zip(&mut done) {
            if done.is_none() {
                match one.as_mut().poll(cx) {
                    Poll::Ready(value) => *done = Some(value),
                    Poll::Pending => waiting = true,
                }
            }
        }
        if waiting {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;
    done.into_iter().flatten().collect()
}

/// A statement as a transaction or [`Database::query_once`] sends it.
enum Op<'a> {
    Query(&'a str, &'a [(&'a (dyn ToSql + Sync), Type)]),
    Execute(&'a str, &'a [(&'a (dyn ToSql + Sync), Type)]),
    Batch(&'a str),
}

/// What a statement gave back.
enum Done {
    Rows(Vec<tokio_postgres::Row>),
    Count(u64),
    Ran,
}

/// A statement running on a connection. Dropped before [`Running::done`],
/// its caller gave up on it (a request past its deadline, a run stopped),
/// and the server is asked to stop it too. Never made for a `COMMIT`,
/// which is left to finish.
struct Running<'c> {
    left: Option<(&'c Rc<Pool>, &'c Conn)>,
    transaction: bool,
}

impl<'c> Running<'c> {
    /// A statement outside any transaction.
    fn alone(pool: &'c Rc<Pool>, conn: &'c Conn) -> Running<'c> {
        Running {
            left: Some((pool, conn)),
            transaction: false,
        }
    }

    /// A statement in a transaction, whose `BEGIN` may be going with it.
    fn within(pool: &'c Rc<Pool>, conn: &'c Conn) -> Running<'c> {
        Running {
            left: Some((pool, conn)),
            transaction: true,
        }
    }

    fn done(mut self) {
        self.left = None;
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        // On Workers a socket belongs to the request that opened it, so
        // there is nothing to ask from.
        if cfg!(target_family = "wasm") {
            return;
        }
        if let Some((pool, conn)) = self.left.take() {
            conn.left.0.tell(Stop {
                token: conn.client.cancel_token(),
                pool: Rc::clone(pool),
                transaction: self.transaction,
                _slot: conn.slot.clone(),
            });
        }
    }
}

/// Where a connection is told that its caller left a statement running.
/// Only a flag is set where the caller is dropped, which may be as its
/// host stops, and the connection's own task does the asking.
#[derive(Default)]
struct Left {
    stop: RefCell<Option<Stop>>,
    /// Whether its client has gone.
    left: std::cell::Cell<bool>,
    waker: RefCell<Option<Waker>>,
}

/// Whoever has a connection's client: dropped with it, it tells the
/// connection's own task.
struct Leaving(Rc<Left>);

impl Drop for Leaving {
    fn drop(&mut self) {
        self.0.left.set(true);
        self.0.wake();
    }
}

/// What a connection's task runs it until.
enum Until {
    Ended,
    /// Its caller left a statement running.
    Stop(Stop),
    /// Its client has gone, and it is closing.
    Left,
}

impl Left {
    fn tell(&self, stop: Stop) {
        *self.stop.borrow_mut() = Some(stop);
        self.wake();
    }

    fn wake(&self) {
        if let Some(waker) = self.waker.borrow_mut().take() {
            waker.wake();
        }
    }

    /// Runs `connection` until it has ended, its caller has left a
    /// statement running or, when its place `waits` for it to close, its
    /// client has gone.
    async fn or_ended(
        &self,
        mut connection: std::pin::Pin<&mut impl Future<Output = ()>>,
        waits: bool,
    ) -> Until {
        std::future::poll_fn(|cx| {
            if connection.as_mut().poll(cx).is_ready() {
                return Poll::Ready(Until::Ended);
            }
            if let Some(stop) = self.stop.borrow_mut().take() {
                return Poll::Ready(Until::Stop(stop));
            }
            if waits && self.left.get() {
                return Poll::Ready(Until::Left);
            }
            *self.waker.borrow_mut() = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}

/// A statement to stop: what names its session to the server, and its
/// connection's place in the share, kept until the server was asked.
struct Stop {
    token: tokio_postgres::CancelToken,
    pool: Rc<Pool>,
    /// Whether it is in a transaction.
    transaction: bool,
    _slot: Slot,
}

impl Stop {
    /// Has the server at `endpoint` stop the statement `connection` left
    /// running, and waits for it to end. PostgreSQL doesn't look for a
    /// client that has gone while it runs one, so without this it works on,
    /// holding its locks, for nobody. It ignores a request that comes
    /// before the statement has begun, so it is asked again until the
    /// connection has ended, for [`STOP_MS`] at most.
    ///
    /// The request names a session, not a statement, so it stops whichever
    /// one the server is at. One in a transaction is asked for only once the
    /// server says the transaction has begun: a `BEGIN` stopped instead
    /// would leave the statement sent behind it to run outside any
    /// transaction, and what it wrote would stay.
    async fn stop(
        self,
        endpoint: &Endpoint,
        mut connection: std::pin::Pin<&mut impl Future>,
        in_transaction: &std::cell::Cell<bool>,
    ) {
        let transport = Rc::clone(&self.pool.transport);
        let _ = within(&*transport, STOP_MS, async {
            let ended = std::future::poll_fn(|cx| {
                if connection.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(true);
                }
                if !self.transaction || in_transaction.get() {
                    return Poll::Ready(false);
                }
                Poll::Pending
            });
            if ended.await {
                return;
            }
            let mut wait = 50;
            loop {
                // What the statement still has to send goes meanwhile.
                let asked = both(self.ask(endpoint), async {
                    within(&*transport, wait, connection.as_mut())
                        .await
                        .is_some()
                });
                if asked.await.1 {
                    return;
                }
                wait *= 2;
            }
        })
        .await;
    }

    /// Asks once, over a connection of its own.
    async fn ask(&self, endpoint: &Endpoint) {
        use tokio::io::AsyncReadExt;
        let Ok((mut stream, _)) = self.pool.open(endpoint, &Rc::default()).await else {
            return;
        };
        if self
            .token
            .clone()
            .cancel_query_raw(&mut stream, NoTls)
            .await
            .is_ok()
        {
            // The server closes it once it has passed the request on.
            let _ = stream.read(&mut [0u8; 1]).await;
        }
    }
}

/// Why a statement gave nothing.
enum Refused {
    /// It ran or might have, and this is what came of it.
    Store(StoreError),
    /// It didn't run, because of how it was prepared, and may be sent again
    /// unnamed.
    Outdated(Outdated),
    /// It ran and gave this, but preparing it for its next use failed,
    /// which aborts a transaction it was in.
    Unprepared(Done, Box<tokio_postgres::Error>),
}

/// Why a prepared statement no longer runs.
enum Outdated {
    /// The schema changed so that it would give columns of other types,
    /// which PostgreSQL refuses a prepared statement for good.
    Changed,
    /// The server hasn't it, or has another by its name: the session isn't
    /// this connection's alone, or something cleared it.
    Missing,
}

impl Outdated {
    /// Whether that is what `error`, of a statement prepared or run by name,
    /// says. The routine tells PostgreSQL's one refusal from others of its
    /// code, whatever language its message is in.
    fn read(error: &tokio_postgres::Error) -> Option<Outdated> {
        let db = error.as_db_error()?;
        if *db.code() == SqlState::INVALID_SQL_STATEMENT_NAME
            || *db.code() == SqlState::DUPLICATE_PSTATEMENT
        {
            return Some(Outdated::Missing);
        }
        (*db.code() == SqlState::FEATURE_NOT_SUPPORTED
            && db.routine() == Some("RevalidateCachedQuery"))
        .then_some(Outdated::Changed)
    }

    fn or_store(error: &tokio_postgres::Error) -> Refused {
        match Outdated::read(error) {
            Some(outdated) => Refused::Outdated(outdated),
            None => Refused::Store(store_error(error)),
        }
    }
}

/// Sends `op` on `conn`. With `named`, a statement `conn` has used before
/// runs by the name it was prepared under, or is prepared for its next use
/// in this one's round trip.
async fn send(conn: &Conn, op: &Op<'_>, named: bool) -> Result<Done, Refused> {
    let client = &conn.client;
    let (sql, params, rows) = match op {
        Op::Query(sql, params) => (*sql, *params, true),
        Op::Execute(sql, params) => (*sql, *params, false),
        Op::Batch(sql) => {
            let ran = client.batch_execute(sql).await;
            return ran
                .map(|()| Done::Ran)
                .map_err(|error| Refused::Store(store_error(&error)));
        }
    };
    let types: Vec<u32> = params.iter().map(|(_, ty)| ty.oid()).collect();
    // tokio-postgres would look up the type a parameter sent without one
    // turns out to have.
    let way = if named
        && conn.naming.get() == Naming::Named
        && !types.contains(&wire::oid::UNSPECIFIED)
    {
        conn.statements.borrow_mut().used(sql, &types)
    } else {
        Way::Unnamed
    };
    if let Way::Named(statement) = &way {
        let params: Vec<&(dyn ToSql + Sync)> = params.iter().map(|(param, _)| *param).collect();
        let ran = if rows {
            client.query(statement, &params).await.map(Done::Rows)
        } else {
            client.execute(statement, &params).await.map(Done::Count)
        };
        return ran.map_err(|error| Outdated::or_store(&error));
    }
    let run = async {
        if rows {
            client.query_typed(sql, params).await.map(Done::Rows)
        } else {
            client.execute_typed(sql, params).await.map(Done::Count)
        }
    };
    if matches!(way, Way::Unnamed) {
        return run
            .await
            .map_err(|error| Refused::Store(store_error(&error)));
    }
    let types: Vec<Type> = params.iter().map(|(_, ty)| ty.clone()).collect();
    let (ran, prepared) = both(run, client.prepare_typed(sql, &types)).await;
    let mut statements = conn.statements.borrow_mut();
    match (ran, prepared) {
        (ran, Ok(statement)) => {
            statements.prepared(sql, statement);
            ran.map_err(|error| Refused::Store(store_error(&error)))
        }
        // The statement's own error is the one to give: preparing it in the
        // transaction it aborted fails after it.
        (Err(error), Err(_)) => {
            statements.forget(sql);
            Err(Refused::Store(store_error(&error)))
        }
        // It stays as one being prepared, so that this isn't tried, and a
        // transaction aborted, each second time it is used.
        (Ok(done), Err(error)) => Err(Refused::Unprepared(done, Box::new(error))),
    }
}

/// A PostgreSQL store, reached through the host's [`Transport`]. It keeps
/// a few connections open between transactions and begins each one at the
/// level it is asked for: read committed for an action that loads no
/// record, repeatable read for any other (area 6). A transaction's `BEGIN`
/// goes with its first statement, in the same round trip, and the
/// runtime's own short steps run as one statement of their own
/// ([`Database::query_once`]), so neither waits on a `BEGIN` or a
/// `COMMIT` of its own (chunk 4.10).
///
/// Its connections are secured as its [`Security`] says (chunk 8.1n):
/// by default TLS, checked against the host's roots, to any server but
/// this machine, after PostgreSQL's SSL request, through the transport's
/// upgrade. An address that sets TLS itself (`sslmode`) is refused, since
/// the connection decides.
pub struct Postgres {
    pool: Rc<Pool>,
}

/// What a listening connection heard and hasn't been read, and whether it
/// has ended.
#[derive(Default)]
struct Notified {
    payloads: std::collections::VecDeque<String>,
    waker: Option<Waker>,
    ended: bool,
}

impl Notified {
    fn hear(&mut self, payload: String) {
        self.payloads.push_back(payload);
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }

    fn end(&mut self) {
        self.ended = true;
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }
}

/// A connection that has run `LISTEN` ([`Postgres::listen`]).
pub struct Listening {
    _client: Client,
    _left: Leaving,
    notified: Rc<RefCell<Notified>>,
}

impl fmt::Debug for Listening {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Listening").finish_non_exhaustive()
    }
}

impl Listening {
    /// The next notification's payload; `None` once the connection has
    /// ended, when everything it heard has been read.
    pub async fn next(&self) -> Option<String> {
        std::future::poll_fn(|cx| {
            let mut notified = self.notified.borrow_mut();
            if let Some(payload) = notified.payloads.pop_front() {
                return Poll::Ready(Some(payload));
            }
            if notified.ended {
                return Poll::Ready(None);
            }
            notified.waker = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}

impl fmt::Debug for Postgres {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never the URL: it may hold a password.
        f.debug_struct("Postgres")
            .field("endpoints", &self.pool.endpoints)
            .field("idle", &self.pool.idle.borrow().len())
            .finish_non_exhaustive()
    }
}

impl Postgres {
    /// A store for `url`, in either of libpq's forms
    /// (`postgresql://user@host:port/db` or `host=… dbname=…`); a host
    /// starting with `/` is the folder of a Unix socket. Nothing connects
    /// until the first transaction begins.
    pub fn new(url: &str, transport: Rc<dyn Transport>) -> Result<Postgres, StoreError> {
        Postgres::secured(url, transport, Security::Roots)
    }

    /// A store for `url`, its connections secured as `security` says
    /// (chunk 8.1n). An address that sets TLS itself (`sslmode`,
    /// `sslrootcert` and the rest) is refused.
    pub fn secured(
        url: &str,
        transport: Rc<dyn Transport>,
        security: Security,
    ) -> Result<Postgres, StoreError> {
        Postgres::sharing(url, transport, security, Share::own())
    }

    /// [`Postgres::secured`], drawing its connections from `share` with the
    /// worker's other stores (chunk 9.8).
    pub fn sharing(
        url: &str,
        transport: Rc<dyn Transport>,
        security: Security,
        share: Share,
    ) -> Result<Postgres, StoreError> {
        if let Some(key) = jadpo_std::database_tls::tls_parameter(url) {
            return Err(StoreError::Fault(format!(
                "the database URL sets `{key}`, which its connection in `app.jadpo` decides: TLS always, but to this machine"
            )));
        }
        let mut config: Config = url.parse().map_err(|error| {
            StoreError::Fault(format!(
                "the database URL isn't valid: {}",
                describe(&error)
            ))
        })?;
        // TLS, where there is any, is set up before tokio-postgres sees
        // the stream.
        config.ssl_mode(tokio_postgres::config::SslMode::Disable);
        let endpoints = endpoints(&config)?;
        let connect_ms = config.get_connect_timeout().map_or(CONNECT_MS, |timeout| {
            u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX)
        });
        let pool = Rc::new(Pool {
            config,
            endpoints,
            security,
            transport,
            connect_ms,
            idle: RefCell::new(Vec::new()),
            idle_for: std::cell::Cell::new(IDLE_FOR),
            closing_idle: std::cell::Cell::new(false),
            open: Rc::default(),
            opening: Rc::default(),
            share,
            type_names: RefCell::new(HashMap::new()),
            changes: std::cell::Cell::new(0),
            unnamed: std::cell::Cell::new(false),
        });
        let store: Weak<Pool> = Rc::downgrade(&pool);
        pool.share.join(store);
        Ok(Postgres { pool })
    }

    /// Where the store connects, in the order it tries them.
    pub fn endpoints(&self) -> &[Endpoint] {
        &self.pool.endpoints
    }

    /// The store for work that has at most `at_once` connections open at
    /// once, in all its stores (`jadpo_runtime::serve::at_once`): without
    /// this, for work that has one.
    pub fn for_work(self, at_once: usize) -> Postgres {
        self.sized(MAX_OPEN, at_once)
    }

    /// [`Postgres::for_work`], with `size` connections rather than the
    /// [`MAX_OPEN`] a store has: a test's.
    pub fn sized(self, size: usize, at_once: usize) -> Postgres {
        self.pool.share.sized(size, at_once);
        self
    }

    /// The most connections it was told one piece of work has open.
    pub fn at_once(&self) -> usize {
        self.pool.share.at_once()
    }

    /// A connection of its own that has run `LISTEN` for `channel`, an
    /// identifier the runtime names (area 7, "Where it runs"; chunk WS2):
    /// each notification's payload as it comes, until the connection ends.
    pub fn listen<'a>(
        &'a self,
        channel: &'a str,
    ) -> LocalFuture<'a, Result<Listening, StoreError>> {
        Box::pin(async move {
            if !channel
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
            {
                return Err(StoreError::Fault(format!(
                    "`{channel}` isn't a channel this driver listens on"
                )));
            }
            let notified = Rc::new(RefCell::new(Notified::default()));
            let slot = self.pool.stand().await;
            let opening = self.pool.share.begin_opening(&self.pool.opening);
            let (client, _, left, _) = self
                .pool
                .connect_hearing(Some(&slot), &opening, Some(&notified))
                .await?;
            drop(opening);
            client
                .batch_execute(&format!("LISTEN {channel}"))
                .await
                .map_err(|error| store_error(&error))?;
            Ok(Listening {
                _client: client,
                _left: left,
                notified,
            })
        })
    }

    /// Runs statements without parameters outside any transaction, on a
    /// connection of their own: for what PostgreSQL refuses inside one,
    /// such as `CREATE DATABASE`. Tools and the test harness use it;
    /// actions never do, since everything they run is in their
    /// transaction.
    pub fn batch_outside_transaction<'a>(
        &'a self,
        sql: &'a str,
    ) -> LocalFuture<'a, Result<(), StoreError>> {
        Box::pin(async move {
            let (client, ..) = self.pool.connect(None).await?;
            client
                .batch_execute(sql)
                .await
                .map_err(|error| store_error(&error))
        })
    }

    /// PostgreSQL's plan for `sql`, whose parameters have the column types
    /// `types`, one line each (area 14, `jadpo sql --explain`): the generic
    /// plan, made for any values, as a fixed statement is run with, and
    /// without costs, which change with the server and its statistics. On
    /// a connection of its own, so the prepared statement and the setting
    /// go with it; nothing runs, since `EXPLAIN` without `ANALYZE` only
    /// plans.
    pub fn explain<'a>(
        &'a self,
        sql: &'a str,
        types: &'a [String],
    ) -> LocalFuture<'a, Result<Vec<String>, StoreError>> {
        Box::pin(async move {
            let (client, ..) = self.pool.connect(None).await?;
            let failed = |error: tokio_postgres::Error| match error.as_db_error() {
                Some(db) => StoreError::Fault(db.message().to_string()),
                None => store_error(&error),
            };
            let typed = if types.is_empty() {
                String::new()
            } else {
                format!("({})", types.join(", "))
            };
            client
                .batch_execute(&format!(
                    "SET plan_cache_mode = force_generic_plan; PREPARE jadpo_explained{typed} AS {sql}"
                ))
                .await
                .map_err(failed)?;
            let values = if types.is_empty() {
                String::new()
            } else {
                format!("({})", vec!["NULL"; types.len()].join(", "))
            };
            let rows = client
                .simple_query(&format!(
                    "EXPLAIN (COSTS OFF) EXECUTE jadpo_explained{values}"
                ))
                .await
                .map_err(failed)?;
            Ok(rows
                .iter()
                .filter_map(|message| match message {
                    tokio_postgres::SimpleQueryMessage::Row(row) => row.get(0).map(str::to_string),
                    _ => None,
                })
                .collect())
        })
    }

    /// [`Database::query_once`] for work that has `held` open.
    async fn once(
        &self,
        sql: &str,
        params: &[SqlValue],
        held: Holding,
    ) -> Result<Vec<Row>, StoreError> {
        let bound = bind(params)?;
        let typed = typed(&bound);
        loop {
            let conn = self.pool.take(&held).await?;
            let before = conn.written.get();
            let running = Running::alone(&self.pool, &conn);
            let op = Op::Query(sql, &typed);
            let asking = send_asking(&conn, &self.pool, &op, true);
            let ((), answered) = both(conn.settle(), asking).await;
            running.done();
            match answered {
                // Outside a transaction, failing to prepare it for the
                // next time undoes nothing.
                Ok(done) | Err(Refused::Unprepared(done, _)) => {
                    let read = match done {
                        Done::Rows(rows) => read_rows(&conn.client, &self.pool, sql, &rows).await,
                        Done::Count(_) | Done::Ran => Ok(Vec::new()),
                    };
                    self.pool.give_back(conn);
                    return read;
                }
                // Refused before it ran, so it goes again, unnamed.
                Err(Refused::Outdated(why)) => {
                    self.pool.outdated(&conn, &why);
                    self.pool.give_back(conn);
                }
                Err(Refused::Store(error)) => {
                    if conn.reused
                        && error == StoreError::Unavailable
                        && conn.written.get() == before
                    {
                        continue;
                    }
                    self.pool.give_back(conn);
                    return Err(error);
                }
            }
        }
    }
}

impl Database for Postgres {
    fn begin_at(
        &self,
        isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        self.begin_holding(isolation, false, &Holding::default())
    }

    fn begin_read_only(
        &self,
        isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        self.begin_holding(isolation, true, &Holding::default())
    }

    /// Takes a connection, opening one when none is idle, and leaves the
    /// `BEGIN` to go with the first statement.
    fn begin_holding(
        &self,
        isolation: Isolation,
        read_only: bool,
        held: &Holding,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        let held = held.clone();
        Box::pin(async move {
            let conn = self.pool.take(&held).await?;
            let (begin, ending) = if read_only {
                (begin_read_only_sql(isolation), Ending::Asked)
            } else {
                (begin_sql(isolation), Ending::Writes)
            };
            Ok(Box::new(PgTransaction {
                conn: Some(conn),
                pool: Rc::clone(&self.pool),
                begin: Some(begin),
                ending,
                failed: None,
                saved: Vec::new(),
                batched: false,
                counted: held.one(),
            }) as Box<dyn Transaction>)
        })
    }

    /// The statement on an idle connection, or a new one, outside any
    /// transaction, so PostgreSQL commits it as it runs. A connection the
    /// server closed while it was idle never ran it, so the statement is
    /// sent again on another, but only when none of it was written: once
    /// it went, the server may have committed it, and it is never sent
    /// twice (chunk 8.4d).
    fn query_once<'a>(
        &'a self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        Box::pin(self.once(sql, params, Holding::default()))
    }

    fn query_once_holding<'a>(
        &'a self,
        sql: &'a str,
        params: &'a [SqlValue],
        held: &'a Holding,
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        Box::pin(self.once(sql, params, held.clone()))
    }

    /// An advisory lock on a connection of its own, outside the pool's,
    /// which ends with that connection (chunk WS4): a server that is lost
    /// lets go of it when PostgreSQL sees its session close.
    fn hold(
        &self,
        key: i64,
    ) -> LocalFuture<'_, Result<Option<Box<dyn jadpo_runtime::HeldLock>>, StoreError>> {
        Box::pin(async move {
            let slot = self.pool.stand().await;
            let (client, _, left, _) = self.pool.connect(Some(&slot)).await?;
            let row = client
                .query_one("SELECT pg_try_advisory_lock($1)", &[&key])
                .await
                .map_err(|error| store_error(&error))?;
            let held: bool = row.try_get(0).map_err(|error| store_error(&error))?;
            Ok(held.then(|| {
                Box::new(PgLock {
                    client,
                    _left: left,
                }) as Box<dyn jadpo_runtime::HeldLock>
            }))
        })
    }
}

/// An advisory lock's session: dropped, its connection closes and the
/// lock ends.
struct PgLock {
    client: Client,
    _left: Leaving,
}

impl jadpo_runtime::HeldLock for PgLock {
    fn still_held(&self) -> LocalFuture<'_, bool> {
        Box::pin(async move {
            !self.client.is_closed() && self.client.simple_query("SELECT 1").await.is_ok()
        })
    }
}

/// An open transaction on one connection. Dropped without a commit or a
/// rollback, it drops its connection, and closing the connection aborts
/// the transaction on the server.
struct PgTransaction {
    /// Its connection: `None` only once it was lost finding another.
    conn: Option<Conn>,
    pool: Rc<Pool>,
    /// The `BEGIN` its first statement sends with it, until it is sent.
    begin: Option<&'static str>,
    ending: Ending,
    /// The first error a statement gave: PostgreSQL aborts the transaction
    /// then, and answers a later `COMMIT` by rolling back.
    failed: Option<StoreError>,
    /// What `failed` was at each savepoint still open, latest last: going
    /// back to one undoes the error after it.
    saved: Vec<Option<StoreError>>,
    /// Whether it ran SQL of its caller's own, such as a migration's: what
    /// follows may read tables it has just changed, so it names nothing.
    batched: bool,
    /// Its connection, among those its work has open.
    counted: HeldConnection,
}

/// When a transaction's `COMMIT` goes.
#[derive(Debug)]
enum Ending {
    /// Once it is asked for: it may write.
    Writes,
    /// Once it is asked for, or with its last statement: it only reads.
    Asked,
    /// With the next statement, its last ([`Transaction::last`]).
    Next,
    /// It went, and this is what came of it.
    Ended(Result<(), StoreError>),
}

/// What a statement after a transaction's last is refused with.
const AFTER_LAST: &str = "PostgreSQL client: a statement after its transaction's last";

impl PgTransaction {
    fn note<T>(&mut self, result: Result<T, StoreError>) -> Result<T, StoreError> {
        if let Err(error) = &result
            && self.failed.is_none()
        {
            self.failed = Some(error.clone());
        }
        result
    }

    /// What a statement refused on `conn` in this transaction means to the
    /// runtime. One that couldn't run as it was prepared leaves the
    /// transaction aborted, and the action runs again without it.
    fn refused(pool: &Pool, conn: &Conn, refused: Refused) -> StoreError {
        let refused = match refused {
            Refused::Unprepared(_, error) => Outdated::or_store(&error),
            other => other,
        };
        match refused {
            Refused::Outdated(why) => {
                pool.outdated(conn, &why);
                StoreError::ConcurrentChange
            }
            Refused::Store(error) => error,
            Refused::Unprepared(_, error) => store_error(&error),
        }
    }

    /// Sends `op`, with the transaction's `BEGIN` before it in the same
    /// round trip when it is the first. A connection that was idle and
    /// turns out closed began nothing and ran nothing, so both go again
    /// on another. `BEGIN` fails only when its connection does, and then
    /// the statement after it does too. A first statement that couldn't run
    /// as it was prepared goes again too, in a transaction begun again.
    ///
    /// The last statement of one that only reads takes the `COMMIT` with it
    /// too, which PostgreSQL answers by rolling back when the statement was
    /// refused.
    async fn run(&mut self, op: Op<'_>) -> Result<Done, StoreError> {
        if matches!(self.ending, Ending::Ended(_)) {
            return self.note(Err(StoreError::Fault(AFTER_LAST.into())));
        }
        let last = matches!(self.ending, Ending::Next);
        let named = !self.batched;
        let Some(begin) = self.begin.take() else {
            let done = match &self.conn {
                Some(conn) => {
                    let running = Running::within(&self.pool, conn);
                    let asking = send_asking(conn, &self.pool, &op, named);
                    let (sent, ended) = both(asking, ends(conn, last)).await;
                    if let Some(ended) = ended {
                        self.ending = Ending::Ended(ended);
                    }
                    running.done();
                    sent.map_err(|refused| Self::refused(&self.pool, conn, refused))
                }
                None => Err(StoreError::Unavailable),
            };
            return self.note(done);
        };
        loop {
            let Some(conn) = &self.conn else {
                return self.note(Err(StoreError::Unavailable));
            };
            let running = Running::within(&self.pool, conn);
            let ((), (begun, (done, ended))) = both(
                conn.settle(),
                both(
                    conn.client.batch_execute(begin),
                    both(send_asking(conn, &self.pool, &op, named), ends(conn, last)),
                ),
            )
            .await;
            running.done();
            let error = match (begun, done) {
                (Ok(()), Err(Refused::Outdated(why))) => {
                    self.pool.outdated(conn, &why);
                    let undone = match ended {
                        Some(ended) => ended,
                        None => rolled_back(conn).await,
                    };
                    match undone {
                        Ok(()) => continue,
                        Err(error) => error,
                    }
                }
                (Ok(()), done) => {
                    if let Some(ended) = ended {
                        self.ending = Ending::Ended(ended);
                    }
                    let done = done.map_err(|refused| Self::refused(&self.pool, conn, refused));
                    return self.note(done);
                }
                (Err(error), _) => store_error(&error),
            };
            if conn.reused && error == StoreError::Unavailable {
                // Its place goes back before another is taken.
                self.conn = None;
                let held = self.counted.back();
                match self.pool.take(&held).await {
                    Ok(conn) => {
                        self.counted = held.one();
                        self.conn = Some(conn);
                        continue;
                    }
                    Err(error) => return self.note(Err(error)),
                }
            }
            return self.note(Err(error));
        }
    }

    /// Sends `reads` together and gives what each found, as far as the
    /// first refused. PostgreSQL runs them in order and, once it refuses
    /// one, answers those after it only that the transaction is aborted.
    async fn run_each(&mut self, reads: &[Reading<'_>]) -> Readings {
        let mut read = Readings::with_capacity(reads.len());
        if matches!(self.ending, Ending::Ended(_)) {
            read.push(Err(StoreError::Fault(AFTER_LAST.into())));
            return read;
        }
        let Some(conn) = &self.conn else {
            read.push(Err(StoreError::Unavailable));
            return read;
        };
        let mut bound = Vec::with_capacity(reads.len());
        let mut unbound = None;
        for reading in reads {
            match bind(&reading.params) {
                Ok(params) => bound.push(params),
                Err(error) => {
                    unbound = Some(error);
                    break;
                }
            }
        }
        let typed: Vec<_> = bound.iter().map(|params| typed(params)).collect();
        let ops: Vec<_> = reads
            .iter()
            .zip(&typed)
            .map(|(reading, params)| Op::Query(reading.sql, params))
            .collect();
        let named = !self.batched;
        let running = Running::within(&self.pool, conn);
        // One of them asks for the types' names, if any expects to need them.
        let asking = reads
            .iter()
            .position(|reading| expects_names(&self.pool, reading.sql));
        let sent = all_of(
            ops.iter()
                .enumerate()
                .map(|(at, op)| {
                    let pool = &self.pool;
                    Box::pin(async move {
                        if asking == Some(at) {
                            send_asking(conn, pool, op, named).await
                        } else {
                            send(conn, op, named).await
                        }
                    }) as std::pin::Pin<Box<_>>
                })
                .collect(),
        )
        .await;
        running.done();
        let mut found = Vec::with_capacity(sent.len());
        let mut refused = None;
        for done in sent {
            match done {
                Ok(Done::Rows(rows)) => found.push(rows),
                Ok(Done::Count(_) | Done::Ran) => found.push(Vec::new()),
                Err(error) => {
                    refused = Some(Self::refused(&self.pool, conn, error));
                    break;
                }
            }
        }
        for (rows, reading) in found.iter().zip(reads) {
            // The names of an extension's types can't be asked for in a
            // transaction a later read aborted: that read's error is why.
            let rows = match names_of(&conn.client, &self.pool, reading.sql, rows).await {
                Ok(()) => read_named(&self.pool, rows),
                Err(error) => Err(refused.take().unwrap_or(error)),
            };
            let failed = rows.is_err();
            read.push(rows);
            if failed {
                refused = None;
                unbound = None;
                break;
            }
        }
        if let Some(error) = refused {
            read.push(Err(error));
            unbound = None;
        }
        if let (Some(Err(error)), None) = (read.last(), &self.failed) {
            self.failed = Some(error.clone());
        }
        read.extend(unbound.map(Err));
        read
    }

    /// Ends the transaction with `sql`, keeping the connection for the next
    /// one if it is still sound. One that never began sends nothing.
    async fn end(self, sql: &str) -> Result<(), StoreError> {
        let PgTransaction {
            conn,
            pool,
            begin,
            ending,
            ..
        } = self;
        let Some(conn) = conn else {
            return Err(StoreError::Unavailable);
        };
        // A connection that couldn't end its transaction is dropped.
        if let Ending::Ended(ended) = ending {
            ended?;
        } else if begin.is_none() {
            conn.client
                .batch_execute(sql)
                .await
                .map_err(|error| store_error(&error))?;
        }
        pool.give_back(conn);
        Ok(())
    }
}

/// Sends `COMMIT` on `conn` behind its transaction's `last` statement;
/// `None` for any other.
async fn ends(conn: &Conn, last: bool) -> Option<Result<(), StoreError>> {
    if !last {
        return None;
    }
    let ended = conn.client.batch_execute("COMMIT").await;
    Some(ended.map_err(|error| store_error(&error)))
}

async fn rolled_back(conn: &Conn) -> Result<(), StoreError> {
    let ended = conn.client.batch_execute("ROLLBACK").await;
    ended.map_err(|error| store_error(&error))
}

impl Transaction for PgTransaction {
    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        Box::pin(async move {
            let bound = bind(params)?;
            let typed = typed(&bound);
            match self.run(Op::Query(sql, &typed)).await? {
                Done::Rows(rows) => {
                    let read = match &self.conn {
                        Some(conn) => read_rows(&conn.client, &self.pool, sql, &rows).await,
                        None => Err(StoreError::Unavailable),
                    };
                    self.note(read)
                }
                Done::Count(_) | Done::Ran => Ok(Vec::new()),
            }
        })
    }

    fn execute<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<u64, StoreError>> {
        Box::pin(async move {
            let bound = bind(params)?;
            let typed = typed(&bound);
            match self.run(Op::Execute(sql, &typed)).await? {
                Done::Count(count) => Ok(count),
                Done::Rows(rows) => Ok(rows.len() as u64),
                Done::Ran => Ok(0),
            }
        })
    }

    fn batch<'a>(&'a mut self, sql: &'a str) -> LocalFuture<'a, Result<(), StoreError>> {
        self.batched = true;
        Box::pin(async move { self.run(Op::Batch(sql)).await.map(|_| ()) })
    }

    /// In one round trip, `BEGIN` and the first going before the rest when
    /// nothing has been sent yet.
    fn query_each<'a>(&'a mut self, reads: &'a [Reading<'a>]) -> LocalFuture<'a, Readings> {
        Box::pin(async move {
            let mut read = Readings::with_capacity(reads.len());
            let mut rest = reads;
            // Only one statement can be the last.
            if reads.len() > 1 && matches!(self.ending, Ending::Next) {
                self.ending = Ending::Asked;
            }
            if self.begin.is_some()
                && let Some((first, others)) = reads.split_first()
            {
                let rows = self.query(first.sql, &first.params).await;
                let refused = rows.is_err();
                read.push(rows);
                if refused {
                    return read;
                }
                rest = others;
            }
            if !rest.is_empty() {
                read.extend(self.run_each(rest).await);
            }
            read
        })
    }

    fn last(&mut self) {
        if matches!(self.ending, Ending::Asked) {
            self.ending = Ending::Next;
        }
    }

    fn savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        Box::pin(async move {
            self.run(Op::Batch(jadpo_runtime::SAVEPOINT)).await?;
            self.saved.push(self.failed.clone());
            Ok(())
        })
    }

    fn release_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        Box::pin(async move {
            self.run(Op::Batch(jadpo_runtime::RELEASE_SAVEPOINT))
                .await?;
            self.saved.pop();
            Ok(())
        })
    }

    fn rollback_to_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        Box::pin(async move {
            self.run(Op::Batch(jadpo_runtime::ROLLBACK_TO_SAVEPOINT))
                .await?;
            // The refused statement is undone, and with it its error.
            self.failed = self.saved.pop().flatten();
            Ok(())
        })
    }

    fn commit(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        Box::pin(async move {
            let this = *self;
            match this.failed.clone() {
                // PostgreSQL would roll back anyway; say why.
                Some(error) => {
                    this.end("ROLLBACK").await?;
                    Err(error)
                }
                None => this.end("COMMIT").await,
            }
        })
    }

    fn rollback(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        Box::pin(async move { (*self).end("ROLLBACK").await })
    }
}

/// A parameter, sent in its binary format with the type its value names.
#[derive(Debug)]
struct Param<'a> {
    value: &'a SqlValue,
    ty: Type,
}

fn bind(params: &[SqlValue]) -> Result<Vec<Param<'_>>, StoreError> {
    params
        .iter()
        .map(|value| {
            let oid = wire::param_oid(value.ty());
            // A vector's and a geography's types are their extensions',
            // whose numbers differ in each database: sent with none,
            // PostgreSQL infers each from the column it meets (chunks 5.5v1
            // and 5.5u4).
            if oid == wire::oid::UNSPECIFIED {
                let ty = Type::new("unknown".into(), oid, Kind::Pseudo, "pg_catalog".into());
                return Ok(Param { value, ty });
            }
            let ty = Type::from_oid(oid).ok_or_else(|| {
                StoreError::Fault(format!("PostgreSQL client: no built-in type has OID {oid}"))
            })?;
            Ok(Param { value, ty })
        })
        .collect()
}

fn typed<'p>(bound: &'p [Param<'_>]) -> Vec<(&'p (dyn ToSql + Sync), Type)> {
    bound
        .iter()
        .map(|param| (param as &(dyn ToSql + Sync), param.ty.clone()))
        .collect()
}

impl ToSql for Param<'_> {
    fn to_sql(
        &self,
        _ty: &Type,
        out: &mut BytesMut,
    ) -> Result<IsNull, Box<dyn std::error::Error + Sync + Send>> {
        let mut bytes = Vec::new();
        if wire::encode(self.value, &mut bytes)? {
            out.extend_from_slice(&bytes);
            Ok(IsNull::No)
        } else {
            Ok(IsNull::Yes)
        }
    }

    fn accepts(_ty: &Type) -> bool {
        // The type sent is the value's own, chosen in `bind`.
        true
    }

    to_sql_checked!();
}

/// A column's value as the runtime reads it.
struct Cell(SqlValue);

impl<'a> FromSql<'a> for Cell {
    fn from_sql(
        ty: &Type,
        raw: &'a [u8],
    ) -> Result<Cell, Box<dyn std::error::Error + Sync + Send>> {
        Ok(Cell(wire::decode(ty.oid(), raw)?))
    }

    fn from_sql_null(ty: &Type) -> Result<Cell, Box<dyn std::error::Error + Sync + Send>> {
        match wire::column_type(ty.oid()) {
            Some(sql_type) => Ok(Cell(SqlValue::Null(sql_type))),
            None => Err(format!("the runtime doesn't read type {}", ty.name()).into()),
        }
    }

    fn accepts(ty: &Type) -> bool {
        wire::column_type(ty.oid()).is_some()
    }
}

/// A column's bytes as the server sent them, or none for a null.
struct Raw<'a>(Option<&'a [u8]>);

impl<'a> FromSql<'a> for Raw<'a> {
    fn from_sql(
        _ty: &Type,
        raw: &'a [u8],
    ) -> Result<Raw<'a>, Box<dyn std::error::Error + Sync + Send>> {
        Ok(Raw(Some(raw)))
    }

    fn from_sql_null(_ty: &Type) -> Result<Raw<'a>, Box<dyn std::error::Error + Sync + Send>> {
        Ok(Raw(None))
    }

    fn accepts(_ty: &Type) -> bool {
        true
    }
}

// The names of extensions' types (chunk 8.2n). A connection pool asks for
// each once, so on Workers, where a pool lasts one request, a request that
// reads one paid a round trip for it. What a thread remembers across pools
// is only which statements needed a name, never a name or a number, so
// that the next pool asks beside such a statement, in its round trip, and
// reads the answer the database gives then (chunk 9.6). A memory that is
// out of date costs one small query, or the round trip it would have
// saved, and no value is read by it.

thread_local! {
    /// The statements, by hash, whose rows had a column of a type only the
    /// database knows: an isolate's, on Workers.
    static TYPED: RefCell<HashSet<u64>> = RefCell::default();
}

/// How many statements [`TYPED`] holds before it starts again.
const TYPED_KEPT: usize = 512;

fn statement_key(sql: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    sql.hash(&mut hasher);
    hasher.finish()
}

/// Notes whether `sql`'s rows had such a column.
fn note_typed(sql: &str, typed: bool) {
    TYPED.with(|statements| {
        let mut statements = statements.borrow_mut();
        if typed {
            if statements.len() >= TYPED_KEPT {
                statements.clear();
            }
            statements.insert(statement_key(sql));
        } else if !statements.is_empty() {
            statements.remove(&statement_key(sql));
        }
    });
}

/// Whether `pool` has no names yet and `sql` needed one before.
fn expects_names(pool: &Pool, sql: &str) -> bool {
    pool.type_names.borrow().is_empty()
        && TYPED.with(|statements| {
            let statements = statements.borrow();
            !statements.is_empty() && statements.contains(&statement_key(sql))
        })
}

/// [`send`], asking in the same round trip for the names of the extensions'
/// types the runtime reads when `op` is expected to need one.
async fn send_asking(conn: &Conn, pool: &Pool, op: &Op<'_>, named: bool) -> Result<Done, Refused> {
    if matches!(op, Op::Query(sql, _) if expects_names(pool, sql)) {
        // Boxed, so that a statement's future is no larger for it: every
        // statement's was, by some 20,000 instructions a request.
        Box::pin(send_beside_names(conn, pool, op, named)).await
    } else {
        send(conn, op, named).await
    }
}

/// `op` and the question about the names, sent together. The question
/// failing fails the statement, since in a transaction it aborts it.
async fn send_beside_names(
    conn: &Conn,
    pool: &Pool,
    op: &Op<'_>,
    named: bool,
) -> Result<Done, Refused> {
    let ask = conn.client.query_typed(EXTENSION_TYPES, &[]);
    let (sent, answer) = both(send(conn, op, named), ask).await;
    match (sent, answer) {
        (sent, Ok(rows)) => match keep_names(pool, &rows) {
            Ok(()) => sent,
            Err(error) => sent.and(Err(Refused::Store(error))),
        },
        (sent, Err(error)) => sent.and(Err(Refused::Store(store_error(&error)))),
    }
}

/// The numbers and names of the types [`read_extension_cell`] reads.
const EXTENSION_TYPES: &str =
    "SELECT oid, typname FROM pg_catalog.pg_type WHERE typname IN ('vector', 'geography')";

/// Keeps each row's number and name in `pool`.
fn keep_names(pool: &Pool, rows: &[tokio_postgres::Row]) -> Result<(), StoreError> {
    let mut names = pool.type_names.borrow_mut();
    for row in rows {
        let oid: u32 = row.try_get(0).map_err(|error| store_error(&error))?;
        let name: String = row.try_get(1).map_err(|error| store_error(&error))?;
        names.insert(oid, name);
    }
    Ok(())
}

/// The name of each type a column of `rows`, from `sql`, has that only the
/// database knows, by its number: from the store's, or asked for in one
/// unnamed statement, which any of a pooler's connections answers alike.
async fn names_of(
    client: &Client,
    pool: &Pool,
    sql: &str,
    rows: &[tokio_postgres::Row],
) -> Result<(), StoreError> {
    let Some(row) = rows.first() else {
        return Ok(());
    };
    let mut asked: Vec<u32> = row
        .columns()
        .iter()
        .filter_map(extension_types::hidden_oid)
        .collect();
    note_typed(sql, !asked.is_empty());
    asked.retain(|oid| !pool.type_names.borrow().contains_key(oid));
    if asked.is_empty() {
        return Ok(());
    }
    asked.sort_unstable();
    asked.dedup();
    let named = client
        .query_typed(
            "SELECT oid, typname FROM pg_catalog.pg_type WHERE oid = ANY($1)",
            &[(&asked as &(dyn ToSql + Sync), Type::OID_ARRAY)],
        )
        .await
        .map_err(|error| store_error(&error))?;
    keep_names(pool, &named)
}

/// `rows`, from `sql`, as the runtime reads them, after finding the names of
/// any extension's types among their columns.
async fn read_rows(
    client: &Client,
    pool: &Pool,
    sql: &str,
    rows: &[tokio_postgres::Row],
) -> Result<Vec<Row>, StoreError> {
    names_of(client, pool, sql, rows).await?;
    read_named(pool, rows)
}

/// `rows` as the runtime reads them, their types' names known.
fn read_named(pool: &Pool, rows: &[tokio_postgres::Row]) -> Result<Vec<Row>, StoreError> {
    let names = pool.type_names.borrow();
    rows.iter().map(|row| read_row(row, &names)).collect()
}

/// A column of an extension's type by its type's name: pgvector's and
/// PostGIS's, whose numbers differ in each database (chunks 5.5v1 and
/// 5.5u4).
fn read_extension_cell(
    column: &str,
    name: &str,
    raw: Option<&[u8]>,
) -> Result<SqlValue, StoreError> {
    let value = match (name, raw) {
        (wire::VECTOR, Some(raw)) => wire::vector_from_wire(raw),
        (wire::GEOGRAPHY, Some(raw)) => wire::geography_from_wire(raw),
        (wire::VECTOR, None) => return Ok(SqlValue::Null(jadpo_runtime::SqlType::Vector)),
        (wire::GEOGRAPHY, None) => return Ok(SqlValue::Null(jadpo_runtime::SqlType::Geography)),
        _ => {
            return Err(StoreError::Fault(format!(
                "column `{column}` has type {name}, which the runtime doesn't read"
            )));
        }
    };
    value.map_err(|error| {
        StoreError::Fault(format!(
            "column `{column}` of type {name} can't be read: {error}"
        ))
    })
}

fn read_row(row: &tokio_postgres::Row, names: &HashMap<u32, String>) -> Result<Row, StoreError> {
    let mut out = Vec::with_capacity(row.len());
    for (index, column) in row.columns().iter().enumerate() {
        if let Some(oid) = extension_types::hidden_oid(column) {
            let name = names.get(&oid).map_or("an unknown type", String::as_str);
            let raw: Raw<'_> = row.try_get(index).map_err(|error| store_error(&error))?;
            out.push(read_extension_cell(column.name(), name, raw.0)?);
            continue;
        }
        let ty = column.type_();
        if wire::column_type(ty.oid()).is_none() {
            return Err(StoreError::Fault(format!(
                "column `{}` has type {}, which the runtime doesn't read",
                column.name(),
                ty.name()
            )));
        }
        let cell: Cell = row.try_get(index).map_err(|error| store_error(&error))?;
        out.push(cell.0);
    }
    Ok(out)
}

/// Where `config` says to connect: each host with its port, as libpq pairs
/// them.
fn endpoints(config: &Config) -> Result<Vec<Endpoint>, StoreError> {
    let hosts = config.get_hosts();
    let ports = config.get_ports();
    if hosts.is_empty() {
        return Err(StoreError::Fault(
            "the database URL names no host".to_string(),
        ));
    }
    hosts
        .iter()
        .enumerate()
        .map(|(index, host)| {
            let port = match ports {
                [] => DEFAULT_PORT,
                [port] => *port,
                _ => *ports.get(index).ok_or_else(|| {
                    StoreError::Fault("the database URL names more hosts than ports".to_string())
                })?,
            };
            Ok(match host {
                Host::Tcp(name) if name.starts_with('/') => Endpoint::Unix {
                    dir: name.clone(),
                    port,
                },
                Host::Tcp(name) => Endpoint::Tcp {
                    host: name.clone(),
                    port,
                },
                #[cfg(unix)]
                Host::Unix(path) => Endpoint::Unix {
                    dir: path.to_string_lossy().into_owned(),
                    port,
                },
            })
        })
        .collect()
}

/// The runtime's reading of a tokio-postgres error.
fn store_error(error: &tokio_postgres::Error) -> StoreError {
    if let Some(db) = error.as_db_error() {
        return classify(Cause::Server {
            code: db.code().code(),
            constraint: db.constraint(),
            message: db.message(),
        });
    }
    let io = error
        .source()
        .is_some_and(|source| source.is::<std::io::Error>());
    if error.is_closed() || io {
        return classify(Cause::Lost);
    }
    classify(Cause::Other(&describe(error)))
}

/// An error with its cause, which tokio-postgres's own message leaves out.
fn describe(error: &tokio_postgres::Error) -> String {
    match error.source() {
        Some(source) => format!("{error}: {source}"),
        None => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io;

    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

    use super::*;

    /// What the scripted host saw a store do.
    #[derive(Debug, Default)]
    struct Seen {
        connected: Vec<Endpoint>,
        /// Each upgrade's name, and whether it trusted a connection's own
        /// authority rather than the host's roots.
        upgraded: Vec<(String, bool)>,
        /// How long each timer was set for.
        slept: Vec<u64>,
    }

    /// A host whose every connection is one end of a pipe the test holds
    /// the other end of, and whose upgrade fails the check when told to:
    /// at once, as natively, or at the first write over it, as Workers
    /// reports one.
    struct Scripted {
        seen: RefCell<Seen>,
        server: RefCell<Option<DuplexStream>>,
        refuse_certificate: bool,
        refuse_at_first_write: bool,
        /// The host its platform's pooler is at, if any.
        pooler: Option<&'static str>,
        /// Whether a timer goes off, at once, rather than never.
        timers_end: bool,
    }

    impl Scripted {
        fn new(refuse_certificate: bool) -> Rc<Scripted> {
            Rc::new(Scripted {
                seen: RefCell::default(),
                server: RefCell::new(None),
                refuse_certificate,
                refuse_at_first_write: false,
                pooler: None,
                timers_end: false,
            })
        }
    }

    /// An upgraded stream whose certificate check fails as the first bytes
    /// go out, as Workers' `startTls()` reports one.
    struct RefusedAtFirstWrite;

    impl tokio::io::AsyncRead for RefusedAtFirstWrite {
        fn poll_read(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            _: &mut tokio::io::ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            Poll::Ready(Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "TLS with db.example.test: the socket broke",
            )))
        }
    }

    impl tokio::io::AsyncWrite for RefusedAtFirstWrite {
        fn poll_write(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            _: &[u8],
        ) -> Poll<io::Result<usize>> {
            Poll::Ready(Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "TLS with db.example.test: the socket broke",
            )))
        }

        fn poll_flush(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }

        fn poll_shutdown(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    impl Transport for Scripted {
        fn connect(&self, endpoint: &Endpoint) -> LocalFuture<'_, io::Result<Box<dyn Stream>>> {
            self.seen.borrow_mut().connected.push(endpoint.clone());
            let (client, server) = tokio::io::duplex(1024);
            *self.server.borrow_mut() = Some(server);
            Box::pin(async move { Ok(Box::new(client) as Box<dyn Stream>) })
        }

        fn upgrade<'a>(
            &'a self,
            stream: Box<dyn Stream>,
            name: &'a str,
            trust: Trust<'a>,
        ) -> LocalFuture<'a, io::Result<Box<dyn Stream>>> {
            self.seen
                .borrow_mut()
                .upgraded
                .push((name.to_string(), matches!(trust, Trust::Authorities(_))));
            let refuse = self.refuse_certificate;
            let at_first_write = self.refuse_at_first_write;
            Box::pin(async move {
                if refuse {
                    Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "invalid peer certificate: UnknownIssuer",
                    ))
                } else if at_first_write {
                    Ok(Box::new(RefusedAtFirstWrite) as Box<dyn Stream>)
                } else {
                    Ok(stream)
                }
            })
        }

        fn spawn(&self, _: LocalFuture<'static, ()>) {}

        fn sleep(&self, millis: u64) -> LocalFuture<'_, ()> {
            self.seen.borrow_mut().slept.push(millis);
            if self.timers_end {
                Box::pin(std::future::ready(()))
            } else {
                Box::pin(std::future::pending())
            }
        }

        fn is_pooler(&self, endpoint: &Endpoint) -> bool {
            matches!((endpoint, self.pooler), (Endpoint::Tcp { host, .. }, Some(pooler)) if host == pooler)
        }
    }

    /// What the store's first connection sent first, the server answering
    /// an SSL request with `answer` and then hanging up.
    fn first_words(
        url: &str,
        security: Security,
        answer: u8,
        refuse_certificate: bool,
    ) -> (Result<(), StoreError>, [u8; 8], Seen) {
        first_words_on(Scripted::new(refuse_certificate), url, security, answer)
    }

    /// [`first_words`] over `host`.
    fn first_words_on(
        host: Rc<Scripted>,
        url: &str,
        security: Security,
        answer: u8,
    ) -> (Result<(), StoreError>, [u8; 8], Seen) {
        let store = Postgres::secured(url, Rc::clone(&host) as Rc<dyn Transport>, security)
            .expect("a store");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let mut first = [0u8; 8];
        let (done, ()) =
            runtime.block_on(both(store.batch_outside_transaction("SELECT 1"), async {
                // The connection opens when the store is first polled.
                let mut server = loop {
                    if let Some(server) = host.server.borrow_mut().take() {
                        break server;
                    }
                    tokio::task::yield_now().await;
                };
                server
                    .read_exact(&mut first)
                    .await
                    .expect("its first words");
                if first == SSL_REQUEST {
                    server.write_all(&[answer]).await.expect("an answer");
                }
            }));
        drop(store);
        let seen = std::mem::take(&mut *host.seen.borrow_mut());
        (done, first, seen)
    }

    fn fault(result: &Result<(), StoreError>) -> &str {
        match result {
            Err(StoreError::Fault(why)) => why,
            other => panic!("a fault, not {other:?}"),
        }
    }

    /// Work that has a connection and waits for another stops waiting after
    /// [`HOLDING_MS`], so work with no deadline of its own, such as a
    /// delivery, never waits for good. Work that has none waits with no
    /// timer: those it waits for all end.
    #[test]
    fn work_that_holds_a_connection_waits_for_another_only_so_long() {
        let host = Rc::new(Scripted {
            timers_end: true,
            ..Rc::into_inner(Scripted::new(false)).expect("its only one")
        });
        let transport = Rc::clone(&host) as Rc<dyn Transport>;
        let store = Postgres::secured("postgres://app@127.0.0.1/app", transport, Security::Roots)
            .expect("a store")
            .sized(2, 2);
        let work = || Holding::of(&jadpo_runtime::MemoryHost::new());
        let mut cx = std::task::Context::from_waker(Waker::noop());
        // Both places are taken: one by work with none, one by work with
        // one already.
        let (first, second) = (work(), work());
        let already = second.one();
        let pool = &store.pool;
        let Poll::Ready(one) = std::pin::pin!(pool.next(first.open())).poll(&mut cx) else {
            panic!("the first place");
        };
        let Poll::Ready(two) = std::pin::pin!(pool.next(second.open())).poll(&mut cx) else {
            panic!("the last place");
        };

        let none = work();
        let mut waits = std::pin::pin!(store.pool.take(&none));
        assert!(waits.as_mut().poll(&mut cx).is_pending());
        assert!(host.seen.borrow().slept.is_empty());

        let third = work();
        let has_one = third.one();
        let ended = std::pin::pin!(store.pool.take(&third)).poll(&mut cx);
        assert!(matches!(ended, Poll::Ready(Err(StoreError::Unavailable))));
        assert_eq!(host.seen.borrow().slept, [HOLDING_MS]);
        drop((one, two, already, has_one));
    }

    #[test]
    fn a_server_elsewhere_is_asked_for_tls_and_refused_without_it() {
        let (done, first, seen) = first_words(
            "postgres://app@db.example.test:6543/app",
            Security::Roots,
            b'N',
            false,
        );
        assert_eq!(first, SSL_REQUEST);
        assert!(seen.upgraded.is_empty());
        assert!(
            fault(&done).contains("`db.example.test` offers no TLS"),
            "{done:?}"
        );
    }

    #[test]
    fn a_server_elsewhere_is_upgraded_against_the_hosts_roots_and_a_refused_certificate_is_a_fault()
    {
        let (done, first, seen) = first_words(
            "postgres://app@db.example.test/app",
            Security::Roots,
            b'S',
            true,
        );
        assert_eq!(first, SSL_REQUEST);
        assert_eq!(seen.upgraded, [("db.example.test".to_string(), false)]);
        assert!(
            fault(&done).contains("failed the certificate check against the public authorities"),
            "{done:?}"
        );
    }

    #[test]
    fn this_machine_is_reached_without_tls_unless_an_authority_is_named() {
        for url in [
            "postgres://app@localhost/app",
            "postgres://app@127.0.0.1/app",
            "postgres://app@[::1]/app",
        ] {
            let (_, first, seen) = first_words(url, Security::Roots, b'S', false);
            assert_ne!(first, SSL_REQUEST, "{url}");
            assert!(seen.upgraded.is_empty(), "{url}");
        }
        let (_, first, seen) = first_words(
            "postgres://app@localhost/app",
            Security::Authorities(vec![vec![0x30]]),
            b'S',
            false,
        );
        assert_eq!(first, SSL_REQUEST);
        assert_eq!(seen.upgraded, [("localhost".to_string(), true)]);
    }

    #[test]
    fn a_private_authority_is_what_the_upgrade_trusts() {
        let (done, _, seen) = first_words(
            "postgres://app@db.internal.example/app",
            Security::Authorities(vec![vec![0x30]]),
            b'S',
            true,
        );
        assert_eq!(seen.upgraded, [("db.internal.example".to_string(), true)]);
        assert!(
            fault(&done).contains("the authority its connection's `authority:` names"),
            "{done:?}"
        );
    }

    /// Workers checks the certificate as the first bytes go out over TLS,
    /// so its upgrade succeeds and the startup's first write fails: the
    /// same fault naming the server as natively, never a store down for
    /// now (chunk 8.2i).
    #[test]
    fn a_check_that_fails_at_the_first_write_after_the_upgrade_is_a_fault() {
        let host = Rc::new(Scripted {
            refuse_at_first_write: true,
            ..Rc::into_inner(Scripted::new(false)).expect("one")
        });
        let (done, first, seen) = first_words_on(
            host,
            "postgres://app@db.example.test/app",
            Security::Roots,
            b'S',
        );
        assert_eq!(first, SSL_REQUEST);
        assert_eq!(seen.upgraded, [("db.example.test".to_string(), false)]);
        assert!(
            fault(&done).contains(
                "the database server at `db.example.test` failed the certificate check against the public authorities"
            ),
            "{done:?}"
        );
    }

    /// The platform's own pooler (Hyperdrive, on Workers) is reached
    /// without TLS, whatever the connection says, since the pooler is what
    /// uses TLS to the database (chunk 8.2i).
    #[test]
    fn the_platforms_pooler_is_reached_without_tls() {
        for security in [
            Security::Roots,
            Security::Authorities(vec![vec![0x30]]),
            Security::Plain,
        ] {
            let host = Rc::new(Scripted {
                pooler: Some("5f0c9a7e2b1d4c3e8f6a7b9c0d1e2f3a.hyperdrive.local"),
                ..Rc::into_inner(Scripted::new(false)).expect("one")
            });
            let (_, first, seen) = first_words_on(
                host,
                "postgresql://app@5f0c9a7e2b1d4c3e8f6a7b9c0d1e2f3a.hyperdrive.local:5432/app",
                security.clone(),
                b'S',
            );
            assert_ne!(first, SSL_REQUEST, "{security:?}");
            assert!(seen.upgraded.is_empty(), "{security:?}");
        }
    }

    #[test]
    fn tls_false_reaches_a_server_elsewhere_without_tls() {
        let (_, first, seen) = first_words(
            "postgres://app@db.example.test/app",
            Security::Plain,
            b'S',
            false,
        );
        assert_ne!(first, SSL_REQUEST);
        assert!(seen.upgraded.is_empty());
        assert_eq!(
            seen.connected,
            [Endpoint::Tcp {
                host: "db.example.test".into(),
                port: 5432
            }]
        );
    }

    #[test]
    fn an_address_that_sets_tls_itself_is_refused() {
        for url in [
            "postgres://app@db.example.test/app?sslmode=require",
            "postgresql://app@localhost/app?sslmode=disable",
            "host=db.example.test sslrootcert=/ca.pem dbname=app",
        ] {
            let refused = Postgres::new(url, Scripted::new(false)).map(|_| ());
            match refused {
                Err(StoreError::Fault(why)) => {
                    assert!(
                        why.contains("its connection in `app.jadpo` decides"),
                        "{why}"
                    );
                    assert!(!why.contains("example"), "never the address: {why}");
                }
                other => panic!("{url}: {other:?}"),
            }
        }
    }

    /// A host whose connections never open, and whose timer goes off at
    /// once, saying how long it was asked to wait.
    #[derive(Default)]
    struct Unreachable {
        connected: RefCell<Vec<Endpoint>>,
        waits: RefCell<Vec<u64>>,
    }

    impl Transport for Unreachable {
        fn connect(&self, endpoint: &Endpoint) -> LocalFuture<'_, io::Result<Box<dyn Stream>>> {
            self.connected.borrow_mut().push(endpoint.clone());
            Box::pin(std::future::pending())
        }

        fn spawn(&self, _: LocalFuture<'static, ()>) {}

        fn sleep(&self, millis: u64) -> LocalFuture<'_, ()> {
            self.waits.borrow_mut().push(millis);
            Box::pin(std::future::ready(()))
        }
    }

    /// Each attempt at a server is bounded by the address's
    /// `connect_timeout`, or ten seconds, then the next server is tried
    /// (chunk 8.4d), so a start against a server that never answers ends.
    #[test]
    fn an_unreachable_server_is_given_up_on_after_the_connect_timeout() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        for (url, wait) in [
            (
                "postgres://app@db.example.test/app?connect_timeout=3",
                3_000,
            ),
            ("host=db.example.test dbname=app connect_timeout=7", 7_000),
            ("postgres://app@db.example.test/app", CONNECT_MS),
            (
                "postgres://app@db.example.test/app?connect_timeout=0",
                CONNECT_MS,
            ),
        ] {
            let host = Rc::new(Unreachable::default());
            let store = Postgres::new(url, Rc::clone(&host) as Rc<dyn Transport>).expect("a store");
            let done = runtime.block_on(store.batch_outside_transaction("SELECT 1"));
            assert_eq!(done, Err(StoreError::Unavailable), "{url}");
            assert_eq!(*host.waits.borrow(), [wait], "{url}");
        }
        let host = Rc::new(Unreachable::default());
        let store = Postgres::new(
            "postgres://app@one.example.test,two.example.test/app?connect_timeout=2",
            Rc::clone(&host) as Rc<dyn Transport>,
        )
        .expect("a store");
        let done = runtime.block_on(store.batch_outside_transaction("SELECT 1"));
        assert_eq!(done, Err(StoreError::Unavailable));
        assert_eq!(host.connected.borrow().len(), 2, "each server tried");
        assert_eq!(*host.waits.borrow(), [2_000, 2_000]);
    }

    /// A host whose connections are pipes to a PostgreSQL server the test
    /// plays on the same thread ([`play`]), running each connection's task.
    #[derive(Default)]
    struct Played {
        servers: RefCell<Vec<DuplexStream>>,
        connects: std::cell::Cell<usize>,
    }

    impl Transport for Played {
        fn connect(&self, _: &Endpoint) -> LocalFuture<'_, io::Result<Box<dyn Stream>>> {
            self.connects.set(self.connects.get() + 1);
            let (client, server) = tokio::io::duplex(1 << 16);
            self.servers.borrow_mut().push(server);
            Box::pin(async move { Ok(Box::new(client) as Box<dyn Stream>) })
        }

        fn spawn(&self, task: LocalFuture<'static, ()>) {
            tokio::task::spawn_local(task);
        }

        fn sleep(&self, _: u64) -> LocalFuture<'_, ()> {
            Box::pin(std::future::pending())
        }
    }

    /// One message from the client: its type and its body.
    async fn message(server: &mut DuplexStream) -> Option<(u8, Vec<u8>)> {
        let mut kind = [0u8; 1];
        server.read_exact(&mut kind).await.ok()?;
        let mut length = [0u8; 4];
        server.read_exact(&mut length).await.ok()?;
        let mut body = vec![0u8; (u32::from_be_bytes(length) as usize).checked_sub(4)?];
        server.read_exact(&mut body).await.ok()?;
        Some((kind[0], body))
    }

    /// The start-up message, answered as a server that asks for no
    /// password.
    async fn started(server: &mut DuplexStream) -> Option<()> {
        let mut length = [0u8; 4];
        server.read_exact(&mut length).await.ok()?;
        let mut body = vec![0u8; (u32::from_be_bytes(length) as usize).checked_sub(4)?];
        server.read_exact(&mut body).await.ok()?;
        server
            .write_all(b"R\0\0\0\x08\0\0\0\0Z\0\0\0\x05I")
            .await
            .ok()
    }

    /// One statement read to its `Sync`.
    async fn statement(server: &mut DuplexStream) -> Option<()> {
        loop {
            let (kind, _) = message(server).await?;
            if kind == b'S' {
                return Some(());
            }
        }
    }

    /// The answer to a statement that gives no rows.
    const ANSWERED: &[u8] = b"1\0\0\0\x042\0\0\0\x04n\0\0\0\x04C\0\0\0\x0dSELECT 0\0Z\0\0\0\x05I";

    /// How the first connection a played server takes hangs up, once it
    /// has answered its first statement.
    #[derive(Clone, Copy)]
    enum HangUp {
        /// While idle, before another statement comes.
        Idle,
        /// Once it has read the next statement, before answering it.
        Sent,
    }

    /// Plays the server for every connection `host` opens, counting the
    /// statements it reads: the first connection hangs up after its first
    /// statement as `hang_up` says; every other answers each.
    async fn play(host: Rc<Played>, hang_up: HangUp, statements: Rc<std::cell::Cell<usize>>) {
        let mut opened = 0;
        loop {
            let next = host.servers.borrow_mut().pop();
            let Some(mut server) = next else {
                tokio::task::yield_now().await;
                continue;
            };
            opened += 1;
            let first = opened == 1;
            let statements = Rc::clone(&statements);
            tokio::task::spawn_local(async move {
                if started(&mut server).await.is_none() {
                    return;
                }
                let mut read = 0;
                while statement(&mut server).await.is_some() {
                    read += 1;
                    statements.set(statements.get() + 1);
                    if first && read == 2 {
                        return;
                    }
                    if server.write_all(ANSWERED).await.is_err() {
                        return;
                    }
                    if first && matches!(hang_up, HangUp::Idle) {
                        return;
                    }
                }
            });
        }
    }

    /// Runs `work` against a store on `host`, its server played alongside.
    fn against<T>(
        host: &Rc<Played>,
        hang_up: HangUp,
        work: impl AsyncFnOnce(&Postgres) -> T,
    ) -> (T, usize) {
        let store = Postgres::new(
            "postgres://app@localhost/app",
            Rc::clone(host) as Rc<dyn Transport>,
        )
        .expect("a store");
        let statements = Rc::new(std::cell::Cell::new(0));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let local = tokio::task::LocalSet::new();
        let done = local.block_on(&runtime, async {
            let server =
                tokio::task::spawn_local(play(Rc::clone(host), hang_up, Rc::clone(&statements)));
            let done = work(&store).await;
            server.abort();
            done
        });
        (done, statements.get())
    }

    /// An autocommitted statement that went out on a reused connection
    /// which then dropped may have been committed, so it is never sent
    /// again (chunk 8.4d): the store says it is unavailable.
    #[test]
    fn a_statement_sent_on_a_reused_connection_that_drops_is_not_sent_again() {
        let host = Rc::new(Played::default());
        let ((first, second), statements) =
            against(&host, HangUp::Sent, async |store: &Postgres| {
                let first = store.query_once("INSERT INTO t VALUES (1)", &[]).await;
                let second = store.query_once("INSERT INTO t VALUES (2)", &[]).await;
                (first, second)
            });
        assert_eq!(first, Ok(Vec::new()));
        assert_eq!(second, Err(StoreError::Unavailable));
        assert_eq!(statements, 2, "the second statement went once");
        assert_eq!(
            host.connects.get(),
            1,
            "no connection opened to send it again"
        );
    }

    /// A statement still goes through when the connection it was given had
    /// closed while idle, on another.
    #[test]
    fn a_connection_closed_while_idle_sends_its_statement_on_another() {
        let host = Rc::new(Played::default());
        let ((first, second), statements) =
            against(&host, HangUp::Idle, async |store: &Postgres| {
                let first = store.query_once("INSERT INTO t VALUES (1)", &[]).await;
                let second = store.query_once("INSERT INTO t VALUES (2)", &[]).await;
                (first, second)
            });
        assert_eq!(first, Ok(Vec::new()));
        assert_eq!(second, Ok(Vec::new()));
        assert_eq!(statements, 2);
        assert_eq!(host.connects.get(), 2);
    }

    /// What a server read of a cancel request, on a connection of its own:
    /// its length and code.
    const CANCEL: [u8; 8] = [0, 0, 0, 16, 4, 210, 22, 46];

    /// Lets every other task run until it waits.
    async fn settled() {
        for _ in 0..100 {
            tokio::task::yield_now().await;
        }
    }

    /// A cancel request stops whichever statement the server is at, so a
    /// transaction given up on while its `BEGIN` is unanswered is left until
    /// the server has begun it: a `BEGIN` stopped instead would leave the
    /// `INSERT` behind it to commit alone.
    #[test]
    fn a_transaction_given_up_on_is_stopped_only_once_it_has_begun() {
        let host = Rc::new(Played::default());
        let store = Postgres::new(
            "postgres://app@localhost/app",
            Rc::clone(&host) as Rc<dyn Transport>,
        )
        .expect("a store");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        tokio::task::LocalSet::new().block_on(&runtime, async {
            let work = async {
                let mut transaction = store.begin().await.expect("a transaction");
                transaction.execute("INSERT INTO t VALUES (1)", &[]).await
            };
            let read = async {
                while host.servers.borrow().is_empty() {
                    tokio::task::yield_now().await;
                }
                let mut server = host.servers.borrow_mut().pop().expect("a connection");
                started(&mut server).await.expect("it starts");
                let (kind, sql) = message(&mut server).await.expect("a statement");
                assert!(kind == b'Q' && sql.starts_with(b"BEGIN"), "{sql:?}");
                statement(&mut server).await.expect("the INSERT with it");
                server
            };
            let mut server = match first(work, read).await {
                Ok(done) => panic!("it ended unanswered: {done:?}"),
                Err(server) => server,
            };
            settled().await;
            assert_eq!(host.connects.get(), 1, "stopped before it had begun");

            server
                .write_all(b"C\0\0\0\x0aBEGIN\0Z\0\0\0\x05T")
                .await
                .expect("it is told");
            settled().await;
            assert_eq!(host.connects.get(), 2, "stopped once it had");
            let mut asked = host.servers.borrow_mut().pop().expect("the request");
            let mut request = [0u8; 8];
            asked.read_exact(&mut request).await.expect("the request");
            assert_eq!(request, CANCEL);
        });
    }

    /// `work`'s output if it ends first, or `other`'s, `work` dropped.
    async fn first<A, B>(
        work: impl Future<Output = A>,
        other: impl Future<Output = B>,
    ) -> Result<A, B> {
        let mut work = std::pin::pin!(work);
        let mut other = std::pin::pin!(other);
        std::future::poll_fn(|cx| {
            if let Poll::Ready(done) = work.as_mut().poll(cx) {
                return Poll::Ready(Ok(done));
            }
            other.as_mut().poll(cx).map(Err)
        })
        .await
    }

    /// A played server's sockets, counted while they are open.
    struct Counting {
        played: Rc<Played>,
        /// How many have been opened in all.
        opened: std::cell::Cell<usize>,
        open: Rc<std::cell::Cell<usize>>,
        most: std::cell::Cell<usize>,
        /// How many are connecting, and the most that were at once.
        queued: std::cell::Cell<usize>,
        most_queued: std::cell::Cell<usize>,
    }

    /// One of them, how many are open, and how many more times it is asked
    /// to close before it has: a real one takes a while.
    struct CountedStream(DuplexStream, Rc<std::cell::Cell<usize>>, u32);

    impl Drop for CountedStream {
        fn drop(&mut self) {
            self.1.set(self.1.get() - 1);
        }
    }

    impl tokio::io::AsyncRead for CountedStream {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            std::pin::Pin::new(&mut self.0).poll_read(cx, buf)
        }
    }

    impl tokio::io::AsyncWrite for CountedStream {
        fn poll_write(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
            bytes: &[u8],
        ) -> Poll<io::Result<usize>> {
            std::pin::Pin::new(&mut self.0).poll_write(cx, bytes)
        }

        fn poll_flush(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> Poll<io::Result<()>> {
            std::pin::Pin::new(&mut self.0).poll_flush(cx)
        }

        fn poll_shutdown(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> Poll<io::Result<()>> {
            if self.2 > 0 {
                self.2 -= 1;
                cx.waker().wake_by_ref();
                return Poll::Pending;
            }
            std::pin::Pin::new(&mut self.0).poll_shutdown(cx)
        }
    }

    impl Transport for Counting {
        fn connect(&self, _: &Endpoint) -> LocalFuture<'_, io::Result<Box<dyn Stream>>> {
            self.opened.set(self.opened.get() + 1);
            self.open.set(self.open.get() + 1);
            self.most.set(self.most.get().max(self.open.get()));
            let (client, server) = tokio::io::duplex(1 << 16);
            self.played.servers.borrow_mut().push(server);
            let stream = CountedStream(client, Rc::clone(&self.open), 100);
            Box::pin(async move {
                self.queued.set(self.queued.get() + 1);
                let most = self.most_queued.get().max(self.queued.get());
                self.most_queued.set(most);
                for _ in 0..3 {
                    tokio::task::yield_now().await;
                }
                self.queued.set(self.queued.get() - 1);
                Ok(Box::new(stream) as Box<dyn Stream>)
            })
        }

        fn spawn(&self, task: LocalFuture<'static, ()>) {
            tokio::task::spawn_local(task);
        }

        fn sleep(&self, millis: u64) -> LocalFuture<'_, ()> {
            let until = Instant::now() + Duration::from_millis(millis);
            Box::pin(async move {
                while Instant::now() < until {
                    tokio::task::yield_now().await;
                }
            })
        }
    }

    /// A worker's `stores` stores, with `limit` connections between them to
    /// played servers.
    fn sharing(limit: usize, stores: usize) -> (Rc<Counting>, Rc<Vec<Postgres>>) {
        let host = Rc::new(Counting {
            played: Rc::default(),
            opened: std::cell::Cell::new(0),
            open: Rc::default(),
            most: std::cell::Cell::new(0),
            queued: std::cell::Cell::new(0),
            most_queued: std::cell::Cell::new(0),
        });
        let share = Share::new(limit, limit, stores, 0).opening_at_once(3);
        let store = |_| {
            Postgres::sharing(
                "postgres://app@localhost/app",
                Rc::clone(&host) as Rc<dyn Transport>,
                Security::Roots,
                share.clone(),
            )
            .expect("a store")
        };
        let stores = Rc::new((0..stores).map(store).collect());
        (host, stores)
    }

    /// A cold store asked for more than it may have at once opens every
    /// connection it has, a few at a time (chunk 9.9).
    #[test]
    fn a_cold_store_opens_its_connections_a_few_at_a_time() {
        let (host, stores) = sharing(20, 1);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let local = tokio::task::LocalSet::new();
        local.block_on(&runtime, async {
            let server = tokio::task::spawn_local(play_all(Rc::clone(&host.played)));
            let work: Vec<_> = (0..60)
                .map(|_| {
                    let stores = Rc::clone(&stores);
                    let host = Rc::clone(&host);
                    tokio::task::spawn_local(async move {
                        let begun = stores[0].begin_read_only(Isolation::RepeatableRead);
                        let begun = begun.await.expect("a connection");
                        // Kept until every connection is open, so that none
                        // is there to use again before.
                        while host.opened.get() < 20 {
                            tokio::task::yield_now().await;
                        }
                        begun.rollback().await.expect("ended");
                    })
                })
                .collect();
            for work in work {
                work.await.expect("finished");
            }
            assert_eq!((host.opened.get(), host.most.get()), (20, 20));
            assert_eq!(host.most_queued.get(), 3);
            server.abort();
        });
    }

    /// A store's idle connection makes way for another store, which opens
    /// its own only once the first one's socket has closed: the server
    /// counts it until then.
    #[test]
    fn a_place_goes_to_another_store_once_its_socket_has_closed() {
        let (host, stores) = sharing(3, 2);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let local = tokio::task::LocalSet::new();
        local.block_on(&runtime, async {
            let server = tokio::task::spawn_local(play_all(Rc::clone(&host.played)));
            // The first store has all three, for work that has one already,
            // then none in use.
            let mut open = Vec::new();
            for _ in 0..3 {
                let held = Holding::of(&jadpo_runtime::MemoryHost::new());
                let _already = held.one();
                let begun = stores[0].begin_holding(Isolation::RepeatableRead, true, &held);
                open.push(begun.await.expect("a connection"));
            }
            for transaction in open {
                transaction.rollback().await.expect("ended");
            }
            assert_eq!(host.open.get(), 3);
            let other = stores[1].begin_read_only(Isolation::RepeatableRead);
            let other = other.await.expect("a connection");
            other.rollback().await.expect("ended");
            assert_eq!((host.open.get(), host.most.get()), (3, 3));
            server.abort();
        });
    }

    /// Closing a connection of a server's total ends only once the server
    /// has closed its side, whatever it sent before that; any other's ends
    /// at once.
    #[test]
    fn a_place_in_a_total_waits_for_the_server_to_close_its_side() {
        use tokio::io::AsyncWrite as _;
        for to_end in [true, false] {
            let (client, mut server) = tokio::io::duplex(1 << 12);
            let mut stream = Counted {
                inner: Box::new(client),
                written: Written::default(),
                described: Described::default(),
                to_end,
            };
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            let sent = std::pin::Pin::new(&mut server).poll_write(&mut cx, &[0; 700]);
            assert!(sent.is_ready());
            let closed = std::pin::Pin::new(&mut stream).poll_shutdown(&mut cx);
            assert_eq!(closed.is_ready(), !to_end);
            drop(server);
            let closed = std::pin::Pin::new(&mut stream).poll_shutdown(&mut cx);
            assert!(matches!(closed, Poll::Ready(Ok(()))));
        }
    }

    /// Has `count` transactions open at once in `store`, then ends them.
    async fn at_once(store: &Postgres, count: usize) {
        let mut open = Vec::new();
        for _ in 0..count {
            let begun = store.begin_read_only(Isolation::RepeatableRead);
            open.push(begun.await.expect("a connection"));
        }
        for transaction in open {
            transaction.rollback().await.expect("ended");
        }
    }

    /// Lets everything else run until `host` has `count` sockets open, for
    /// ten seconds at most.
    async fn until_open(host: &Counting, count: usize) {
        let until = Instant::now() + Duration::from_secs(10);
        while host.open.get() != count && Instant::now() < until {
            tokio::task::yield_now().await;
        }
    }

    /// A store that has had every connection it may keeps them all, so the
    /// next work that needs as many opens none.
    #[test]
    fn a_store_opens_a_connection_once_however_many_are_used_at_once() {
        let (host, stores) = sharing(10, 1);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let local = tokio::task::LocalSet::new();
        local.block_on(&runtime, async {
            let server = tokio::task::spawn_local(play_all(Rc::clone(&host.played)));
            for _ in 0..5 {
                at_once(&stores[0], 10).await;
            }
            assert_eq!((host.opened.get(), host.open.get()), (10, 10));
            server.abort();
        });
    }

    /// Connections nothing uses are closed after a time, but for the last:
    /// work that comes after a quiet spell opens none. That one still makes
    /// way for another store.
    #[test]
    fn a_quiet_store_keeps_one_connection_and_gives_the_others_back() {
        let (host, stores) = sharing(10, 2);
        let store = &stores[0];
        let idle_for = Duration::from_secs(1);
        store.pool.idle_for.set(idle_for);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let local = tokio::task::LocalSet::new();
        local.block_on(&runtime, async {
            let server = tokio::task::spawn_local(play_all(Rc::clone(&host.played)));
            // The tenth is kept for work that has one already.
            at_once(store, 9).await;
            assert_eq!(host.open.get(), 9);
            // One at a time takes the one used last, so the others rest.
            let until = Instant::now() + Duration::from_secs(10);
            while host.open.get() > 1 && Instant::now() < until {
                at_once(store, 1).await;
                tokio::task::yield_now().await;
            }
            assert_eq!((host.opened.get(), host.open.get()), (9, 1));
            // With no more work the last stays, and nothing waits to close it.
            let until = Instant::now() + idle_for * 2;
            while Instant::now() < until {
                tokio::task::yield_now().await;
            }
            assert_eq!(host.open.get(), 1);
            assert!(!store.pool.closing_idle.get());
            at_once(store, 1).await;
            assert_eq!((host.opened.get(), host.open.get()), (9, 1));
            // More work opens more, which go again when it is over.
            at_once(store, 3).await;
            assert_eq!((host.opened.get(), host.open.get()), (11, 3));
            until_open(&host, 1).await;
            assert_eq!(host.open.get(), 1);
            // The other store needs every place, that one's too.
            let mut open = Vec::new();
            for _ in 0..10 {
                let held = Holding::of(&jadpo_runtime::MemoryHost::new());
                let _already = held.one();
                let begun = stores[1].begin_holding(Isolation::RepeatableRead, true, &held);
                open.push(begun.await.expect("a connection"));
            }
            assert_eq!((store.pool.open.get(), host.open.get()), (0, 10));
            assert_eq!(host.most.get(), 10);
            server.abort();
        });
    }

    /// Runs `actions` actions at once on a worker with `limit` connections
    /// for `stores` stores, each of which has a transaction in every store
    /// at once, starting with another: how many finished in five seconds,
    /// and the most sockets open at once.
    fn holding_each(limit: usize, stores: usize, actions: usize) -> (usize, usize) {
        let (host, stores) = sharing(limit, stores);
        let finished = Rc::new(std::cell::Cell::new(0));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let local = tokio::task::LocalSet::new();
        local.block_on(&runtime, async {
            let server = tokio::task::spawn_local(play_all(Rc::clone(&host.played)));
            for action in 0..actions {
                let stores = Rc::clone(&stores);
                let finished = Rc::clone(&finished);
                tokio::task::spawn_local(async move {
                    let mut open = Vec::new();
                    let held = Holding::of(&jadpo_runtime::MemoryHost::new());
                    for next in 0..stores.len() {
                        let store = &stores[(action + next) % stores.len()];
                        let mut transaction = store
                            .begin_holding(Isolation::RepeatableRead, true, &held.here())
                            .await
                            .expect("a connection");
                        transaction.query("SELECT 1", &[]).await.expect("read");
                        open.push(transaction);
                    }
                    while let Some(transaction) = open.pop() {
                        transaction.rollback().await.expect("ended");
                    }
                    finished.set(finished.get() + 1);
                });
            }
            let until = Instant::now() + Duration::from_secs(5);
            while finished.get() < actions && Instant::now() < until {
                tokio::task::yield_now().await;
            }
            server.abort();
        });
        (finished.get(), host.most.get())
    }

    /// Plays the server for every connection `host` opens, answering each
    /// statement.
    async fn play_all(host: Rc<Played>) {
        loop {
            let next = host.servers.borrow_mut().pop();
            let Some(mut server) = next else {
                tokio::task::yield_now().await;
                continue;
            };
            tokio::task::spawn_local(async move {
                if started(&mut server).await.is_none() {
                    return;
                }
                while let Some((kind, body)) = message(&mut server).await {
                    // `BEGIN` and `ROLLBACK` go as simple queries.
                    let answer: &[u8] = match kind {
                        b'Q' if body.starts_with(b"BEGIN") => b"C\0\0\0\x0aBEGIN\0Z\0\0\0\x05T",
                        b'Q' => b"C\0\0\0\x0dROLLBACK\0Z\0\0\0\x05I",
                        b'S' => {
                            b"1\0\0\0\x042\0\0\0\x04n\0\0\0\x04C\0\0\0\x0dSELECT 0\0Z\0\0\0\x05T"
                        }
                        _ => continue,
                    };
                    if server.write_all(answer).await.is_err() {
                        return;
                    }
                }
            });
        }
    }

    /// Actions that each have a connection and need another never wait on
    /// one another for good, however few a worker has, and never open more
    /// than it may (chunk 9.8). Each starts in another store, so without
    /// the rule in [`Share::turn`] they take every connection and none can
    /// have its next.
    #[test]
    fn actions_holding_a_connection_each_all_finish_within_the_share() {
        for (limit, stores) in [(1, 1), (2, 2), (3, 2), (6, 2), (3, 3), (4, 3), (7, 3)] {
            let (finished, most) = holding_each(limit, stores, 24);
            assert_eq!(finished, 24, "{limit} for {stores} stores");
            assert!(most <= limit, "{most} open of {limit}");
        }
    }

    /// What a played database says of one column: its type's number, the
    /// name `pg_type` gives that number, and a value as it sends one.
    #[derive(Clone)]
    struct Column {
        oid: u32,
        name: &'static str,
        value: Vec<u8>,
    }

    /// `[1.0, 2.0]` as pgvector sends it.
    fn a_vector(oid: u32) -> Column {
        let mut value = vec![0, 2, 0, 0];
        value.extend_from_slice(&1.0f32.to_be_bytes());
        value.extend_from_slice(&2.0f32.to_be_bytes());
        Column {
            oid,
            name: "vector",
            value,
        }
    }

    /// A point as PostGIS sends one, in SRID 4326.
    fn a_geography(oid: u32) -> Column {
        let mut value = vec![1, 1, 0, 0, 0x20, 0xe6, 0x10, 0, 0];
        value.extend_from_slice(&1.0f64.to_le_bytes());
        value.extend_from_slice(&2.0f64.to_le_bytes());
        Column {
            oid,
            name: "geography",
            value,
        }
    }

    fn reply(out: &mut Vec<u8>, kind: u8, body: &[u8]) {
        out.push(kind);
        out.extend_from_slice(&(body.len() as u32 + 4).to_be_bytes());
        out.extend_from_slice(body);
    }

    /// A statement's answer: one row of `fields`, each a column's name,
    /// type and value.
    fn one_row(out: &mut Vec<u8>, fields: &[(&str, u32, &[u8])]) {
        reply(out, b'1', b"");
        reply(out, b'2', b"");
        let mut described = (fields.len() as u16).to_be_bytes().to_vec();
        let mut row = described.clone();
        for (name, oid, value) in fields {
            described.extend_from_slice(name.as_bytes());
            described.push(0);
            described.extend_from_slice(&[0; 6]);
            described.extend_from_slice(&oid.to_be_bytes());
            described.extend_from_slice(&[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 1]);
            row.extend_from_slice(&(value.len() as u32).to_be_bytes());
            row.extend_from_slice(value);
        }
        reply(out, b'T', &described);
        reply(out, b'D', &row);
        reply(out, b'C', b"SELECT 1\0");
    }

    /// What a played database was asked.
    #[derive(Default)]
    struct Asked {
        /// The client's writes, each a round trip.
        trips: std::cell::Cell<usize>,
        /// The questions about types' names.
        names: std::cell::Cell<usize>,
        /// Whether it refuses the next such question.
        refuses: std::cell::Cell<bool>,
    }

    /// One connection to a database whose column is `column`, answering
    /// statement by statement.
    async fn catalog(mut server: DuplexStream, column: Column, asked: Rc<Asked>) {
        if started(&mut server).await.is_none() {
            return;
        }
        let mut read = vec![0u8; 1 << 16];
        loop {
            let Ok(count @ 1..) = server.read(&mut read).await else {
                return;
            };
            asked.trips.set(asked.trips.get() + 1);
            let mut rest = &read[..count];
            let mut out = Vec::new();
            let mut sql = String::new();
            while rest.len() >= 5 {
                let kind = rest[0];
                let length = u32::from_be_bytes(rest[1..5].try_into().expect("four")) as usize;
                let body = &rest[5..=length];
                rest = &rest[length + 1..];
                match kind {
                    b'P' => {
                        sql = String::from_utf8_lossy(body).into_owned();
                    }
                    b'Q' => {
                        reply(&mut out, b'C', b"DONE\0");
                        reply(&mut out, b'Z', b"T");
                    }
                    b'S' => {
                        if sql.contains("pg_type") {
                            asked.names.set(asked.names.get() + 1);
                            if asked.refuses.replace(false) {
                                reply(&mut out, b'E', b"SERROR\0C57014\0Mcancelled\0\0");
                            } else {
                                let oid = column.oid.to_be_bytes();
                                one_row(
                                    &mut out,
                                    &[("oid", 26, &oid), ("typname", 19, column.name.as_bytes())],
                                );
                            }
                        } else if sql.contains("plain") {
                            one_row(&mut out, &[("n", 23, &7i32.to_be_bytes())]);
                        } else {
                            one_row(&mut out, &[("v", column.oid, &column.value)]);
                        }
                        reply(&mut out, b'Z', b"I");
                    }
                    _ => {}
                }
            }
            if server.write_all(&out).await.is_err() {
                return;
            }
        }
    }

    /// What `work` does with a store of its own, as a request on Workers
    /// has, against a database whose column is `column`.
    fn on_a_store<T>(
        column: &Column,
        asked: &Rc<Asked>,
        work: impl AsyncFnOnce(&Postgres) -> T,
    ) -> T {
        let host = Rc::new(Played::default());
        let store = Postgres::new(
            "postgres://app@localhost/app",
            Rc::clone(&host) as Rc<dyn Transport>,
        )
        .expect("a store");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let local = tokio::task::LocalSet::new();
        local.block_on(&runtime, async {
            let column = column.clone();
            let asked = Rc::clone(asked);
            let server = tokio::task::spawn_local(async move {
                loop {
                    let next = host.servers.borrow_mut().pop();
                    match next {
                        Some(server) => {
                            tokio::task::spawn_local(catalog(
                                server,
                                column.clone(),
                                Rc::clone(&asked),
                            ));
                        }
                        None => tokio::task::yield_now().await,
                    }
                }
            });
            let done = work(&store).await;
            server.abort();
            done
        })
    }

    /// One read of `column` by `sql`, and how many round trips it took.
    fn request(column: &Column, sql: &'static str) -> (Result<Vec<Row>, StoreError>, usize) {
        let asked = Rc::default();
        let read = on_a_store(column, &asked, async |store: &Postgres| {
            store.query_once(sql, &[]).await
        });
        (read, asked.trips.get())
    }

    fn first_value(read: &Result<Vec<Row>, StoreError>) -> &SqlValue {
        &read.as_ref().expect("read")[0][0]
    }

    /// A statement known to read an extension's type has the type's name
    /// asked for in its own round trip, and the name is the database's
    /// answer then: an extension made again, or another database behind the
    /// same pooler, is read right by the next request (chunk 9.6).
    #[test]
    fn a_later_requests_extension_type_costs_no_round_trip_and_is_never_stale() {
        const SQL: &str = "SELECT v FROM t";
        let (read, trips) = request(&a_vector(16_500), SQL);
        assert!(
            matches!(first_value(&read), SqlValue::Vector(_)),
            "{read:?}"
        );
        assert_eq!(trips, 2, "the read, then its type's name");

        let (read, trips) = request(&a_vector(16_500), SQL);
        assert!(
            matches!(first_value(&read), SqlValue::Vector(_)),
            "{read:?}"
        );
        assert_eq!(trips, 1, "both in one");

        // The extension dropped and created again: a new number.
        let (read, trips) = request(&a_vector(16_600), SQL);
        assert!(
            matches!(first_value(&read), SqlValue::Vector(_)),
            "{read:?}"
        );
        assert_eq!(trips, 1);

        // Another database, where that number is another extension's type.
        let (read, trips) = request(&a_geography(16_500), SQL);
        assert!(
            matches!(first_value(&read), SqlValue::Geography(_)),
            "{read:?}"
        );
        assert_eq!(trips, 1);

        // The column is an ordinary one now: one question too many, once.
        let number = Column {
            oid: 23,
            name: "int4",
            value: 7i32.to_be_bytes().to_vec(),
        };
        let (read, trips) = request(&number, SQL);
        assert_eq!(first_value(&read), &SqlValue::Int4(7));
        assert_eq!(trips, 1);
        let (_, trips) = request(&a_vector(16_500), SQL);
        assert_eq!(trips, 2, "the statement was forgotten");

        // Another statement has asked for nothing.
        let (_, trips) = request(&a_vector(16_500), "SELECT v FROM u");
        assert_eq!(trips, 2);
    }

    /// In a transaction too, the name is asked for with the statement, the
    /// first one with the `BEGIN` before it; statements sent together ask
    /// once between them; and a question the database refuses fails the
    /// statement, whose transaction it aborted.
    #[test]
    fn a_transaction_asks_for_extension_types_names_with_its_statements() {
        const SQL: &str = "SELECT v FROM w";
        let column = a_vector(16_500);
        let both_reads = || {
            [SQL, SQL, SQL].map(|sql| Reading {
                sql,
                params: Vec::new(),
                loads: None,
                variants: Vec::new(),
            })
        };
        let run = |asked: &Rc<Asked>| {
            on_a_store(&column, asked, async |store: &Postgres| {
                let mut transaction = store
                    .begin_at(Isolation::ReadCommitted)
                    .await
                    .expect("begins");
                let first = transaction.query(SQL, &[]).await;
                let after_one = asked.trips.get();
                let second = transaction.query(SQL, &[]).await;
                let reads = both_reads();
                let each = transaction.query_each(&reads).await;
                (first, after_one, second, each)
            })
        };
        // Nothing known yet: asked after the first statement.
        let asked = Rc::default();
        let (first_read, after_one, ..) = run(&asked);
        assert!(first_read.is_ok(), "{first_read:?}");
        assert_eq!(after_one, 2);

        // Known: with the `BEGIN` and the statement, and not again.
        let asked = Rc::default();
        let (first_read, after_one, second, each) = run(&asked);
        assert!(first_read.is_ok() && second.is_ok(), "{first_read:?}");
        assert_eq!(each.len(), 3);
        assert!(each.iter().all(Result::is_ok), "{each:?}");
        assert_eq!(after_one, 1);
        assert_eq!(asked.names.get(), 1);

        // With a later statement, where the first needs no name.
        let asked = Rc::default();
        let later = on_a_store(&column, &asked, async |store: &Postgres| {
            let mut transaction = store
                .begin_at(Isolation::ReadCommitted)
                .await
                .expect("begins");
            transaction
                .query("SELECT n FROM plain", &[])
                .await
                .expect("read");
            transaction.query(SQL, &[]).await
        });
        assert!(later.is_ok(), "{later:?}");
        assert_eq!((asked.trips.get(), asked.names.get()), (2, 1));

        // Statements sent together on a store that has asked nothing.
        let asked = Rc::default();
        let each = on_a_store(&column, &asked, async |store: &Postgres| {
            let mut transaction = store
                .begin_at(Isolation::ReadCommitted)
                .await
                .expect("begins");
            transaction.batch("SET LOCAL x = 1").await.expect("begun");
            let reads = both_reads();
            transaction.query_each(&reads).await
        });
        assert!(each.iter().all(Result::is_ok), "{each:?}");
        assert_eq!((asked.trips.get(), asked.names.get()), (2, 1));

        // Refused.
        let asked = Rc::new(Asked::default());
        asked.refuses.set(true);
        let (first_read, ..) = run(&asked);
        assert!(first_read.is_err(), "{first_read:?}");
    }
}
