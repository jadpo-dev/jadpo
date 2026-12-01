//! The Kafka driver (area 11, "The Kafka driver"; chunk L2g): a connection
//! with `driver: Driver.kafka`, natively, over the host's [`Transport`],
//! speaking Kafka's own protocol ([`wire`]) to Kafka 2.1 or later and to
//! what speaks it: Amazon MSK, Confluent Cloud, Aiven, Redpanda.
//!
//! - **Its brokers.** It bootstraps from `brokers:`, asking each in turn
//!   for the topic's partitions and their leaders, and then reaches each
//!   leader where the cluster says it is. Every connection uses TLS,
//!   checked against the host's roots for the broker's name, but to this
//!   machine; `authority:` checks against that certificate only, even
//!   here; `tls: false` uses none ([`Security`]).
//! - **Signing in.** With a credential, each connection signs in with SASL
//!   before anything else ([`sasl`]): PLAIN, refused to a broker that is
//!   neither this machine nor reached over TLS, since it sends the
//!   password; SCRAM-SHA-256 or -512, which never does, and checks the
//!   broker holds the password too. No password, nonce or proof is ever
//!   logged or written into an error.
//! - **Publishing.** Each event a delivery hands it is one record: keyed
//!   by the event's id, so Kafka's default partitioner would place it as
//!   this does ([`wire::partition_of`]); its value the event's body, as a
//!   webhook posts it; `content-type` and the delivering work's
//!   `traceparent` as headers. It is written uncompressed to the
//!   partition's leader, acknowledged once every replica in sync holds it.
//!   A broker that can't take it now, or no answer, is tried again by the
//!   delivery under the same id; a refusal of the credential or its
//!   rights is `misconfigured`; any other refusal fails it as `refused`.
//! - **Receiving.** As a [`Consumer`]: a member of `group:`, its
//!   partitions handed out by the group's leader with Kafka's own `range`
//!   assignor, starting at the group's committed offsets or, for a
//!   partition the group has never committed, the earliest Kafka keeps.
//!   Each poll heartbeats and joins again once the group rebalances; it
//!   reads only what transactions committed, every codec Kafka names
//!   ([`codec`]). [`Consumer::settle`] commits each partition's offset past
//!   what was kept, and reads again from a message the store couldn't
//!   take. A member that stops leaves when its session lapses, after
//!   [`SESSION_MS`].

pub mod codec;
pub mod sasl;
#[cfg(any(test, feature = "kafka-testing"))]
pub mod testing;
#[cfg(test)]
mod tests;
pub mod wire;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use jadpo_runtime::LocalFuture;
use jadpo_runtime::capability::{Answer, Call, Capability};
use jadpo_runtime::publishing::Published;
use jadpo_runtime::receiving::{Consumer, Polled, Settled};
use jadpo_std::SaslMechanism;
use jadpo_std::kafka::{Broker, this_machine};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{Endpoint, Stream, Transport, Trust, within};
use wire::{Api, Unreadable, code};

/// How long a request waits for its answer, opening its connection
/// included.
pub const ASK_MS: u64 = 10_000;

/// How long the group waits for a member that stops heartbeating before
/// it hands its partitions to the others: Kafka's own default. An app
/// that receives a topic ticks at least every 10 seconds, and each poll
/// heartbeats.
pub const SESSION_MS: i32 = 45_000;

/// How long a rebalance waits for every member to join again.
pub const REBALANCE_MS: i32 = 30_000;

/// The least time between heartbeats.
pub const HEARTBEAT_MS: i64 = 3_000;

/// The most one fetch reads from one partition.
pub const PARTITION_MAX_BYTES: i32 = 1024 * 1024;

/// How long a broker may take to have every replica in sync hold a
/// published record.
pub const PRODUCE_TIMEOUT_MS: i32 = 10_000;

/// The failure code of an event the broker refused.
pub const REFUSED: &str = "refused";

/// How a connection's brokers are reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Security {
    /// TLS checked against the host's roots, but to this machine.
    Roots,
    /// TLS checked against only these authorities, each certificate in
    /// DER, everywhere.
    Authorities(Vec<Vec<u8>>),
    /// No TLS: `tls: false`.
    Plain,
}

/// How a connection signs in.
#[derive(Clone, PartialEq, Eq)]
pub struct Credential {
    pub mechanism: SaslMechanism,
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for Credential {
    /// Never the password.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credential")
            .field("mechanism", &self.mechanism)
            .finish_non_exhaustive()
    }
}

/// What a Kafka connection is built from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub brokers: Vec<Broker>,
    pub topic: String,
    pub group: Option<String>,
    pub credential: Option<Credential>,
    pub security: Security,
}

impl Settings {
    /// Its settings read: `brokers` as `brokers:` lists them, the topic
    /// and group as Kafka names them; why not, never a value, when one
    /// doesn't read or PLAIN would send the password in the clear.
    pub fn new(
        brokers: &str,
        topic: &str,
        group: Option<&str>,
        credential: Option<Credential>,
        security: Security,
    ) -> Result<Settings, String> {
        let brokers =
            jadpo_std::kafka::brokers(brokers).map_err(|why| format!("its `brokers:`: {why}"))?;
        if !jadpo_std::kafka::name_ok(topic) {
            return Err("its `topic:` isn't a name Kafka takes".into());
        }
        if group.is_some_and(|group| !jadpo_std::kafka::name_ok(group)) {
            return Err("its `group:` isn't a name Kafka takes".into());
        }
        if let Some(credential) = &credential
            && credential.mechanism == SaslMechanism::Plain
            && security == Security::Plain
            && brokers.iter().any(|broker| !this_machine(&broker.host))
        {
            return Err(
                "SASL PLAIN without TLS would send its password in the clear to a broker elsewhere"
                    .into(),
            );
        }
        Ok(Settings {
            brokers,
            topic: topic.to_string(),
            group: group.map(str::to_string),
            credential,
            security,
        })
    }
}

/// Why a request got no answer the driver could use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The broker couldn't be reached, or the connection broke before
    /// the request was written: nothing was done.
    Unreachable(String),
    /// The connection broke after the request was written: it may have
    /// been done.
    Lost,
    /// No answer within its time.
    TimedOut,
    /// The broker refused it with this error code.
    Refused(i16),
    /// Signing in failed at this step.
    SignIn(&'static str),
    /// A certificate or name didn't check, the host has no TLS, or PLAIN
    /// would have sent the password in the clear.
    Insecure,
    /// What the broker sent doesn't read.
    Unreadable(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unreachable(broker) => write!(f, "couldn't reach the broker at {broker}"),
            Error::Lost => f.write_str("the connection broke before the broker answered"),
            Error::TimedOut => write!(f, "the broker didn't answer within {ASK_MS} ms"),
            Error::Refused(code) => write!(f, "the broker refused with Kafka's error {code}"),
            Error::SignIn(step) => write!(f, "signing in failed: {step}"),
            Error::Insecure => f.write_str(
                "the broker's certificate or name didn't check, or the credential would have been sent in the clear",
            ),
            Error::Unreadable(what) => write!(f, "the broker sent what Jadpo can't read: {what}"),
        }
    }
}

impl From<Unreadable> for Error {
    fn from(why: Unreadable) -> Error {
        Error::Unreadable(why.0)
    }
}

impl From<sasl::Failed> for Error {
    fn from(why: sasl::Failed) -> Error {
        Error::SignIn(why.0)
    }
}

/// One open connection to a broker, signed in.
struct Conn {
    stream: Box<dyn Stream>,
    next: i32,
}

impl Conn {
    /// `body` sent as `api`'s request, and its answer's body.
    async fn ask(&mut self, api: Api, body: &[u8]) -> Result<Vec<u8>, Error> {
        let correlation = self.next;
        self.next = self.next.wrapping_add(1);
        let bytes = wire::request(api, correlation, body);
        if self.stream.write_all(&bytes).await.is_err() || self.stream.flush().await.is_err() {
            return Err(Error::Unreachable("an open connection".into()));
        }
        let mut size = [0u8; 4];
        self.stream
            .read_exact(&mut size)
            .await
            .map_err(|_| Error::Lost)?;
        let size = usize::try_from(i32::from_be_bytes(size))
            .map_err(|_| Error::Unreadable("an answer of negative size"))?;
        if !(4..=256 * 1024 * 1024).contains(&size) {
            return Err(Error::Unreadable("an answer of impossible size"));
        }
        let mut answer = vec![0u8; size];
        self.stream
            .read_exact(&mut answer)
            .await
            .map_err(|_| Error::Lost)?;
        let (head, body) = answer.split_at(4);
        let got = i32::from_be_bytes([
            head.first().copied().unwrap_or(0),
            head.get(1).copied().unwrap_or(0),
            head.get(2).copied().unwrap_or(0),
            head.get(3).copied().unwrap_or(0),
        ]);
        if got != correlation {
            return Err(Error::Unreadable("an answer to another request"));
        }
        Ok(body.to_vec())
    }
}

/// The topic's partitions and the brokers that lead them.
#[derive(Debug)]
struct Meta {
    brokers: BTreeMap<i32, (String, u16)>,
    /// Each partition and its leader's node, in order.
    partitions: Vec<(i32, i32)>,
}

impl Meta {
    fn leader(&self, partition: i32) -> Option<(String, u16)> {
        let (_, node) = self
            .partitions
            .iter()
            .find(|(known, _)| *known == partition)?;
        self.brokers.get(node).cloned()
    }
}

/// The consumer's place in its group, kept between polls.
#[derive(Debug, Default)]
struct Member {
    coordinator: Option<(String, u16)>,
    id: String,
    generation: i32,
    joined: bool,
    partitions: Vec<i32>,
    /// The next offset to fetch, each partition.
    positions: BTreeMap<i32, i64>,
    /// Fetched and not yet handed out.
    buffered: VecDeque<Polled>,
    /// Handed out by a poll and not yet settled.
    outstanding: Vec<(i32, i64)>,
    heartbeat_at: Option<i64>,
}

/// A connection with `driver: Driver.kafka`.
pub struct Kafka {
    transport: Rc<dyn Transport>,
    settings: Settings,
    idle: RefCell<BTreeMap<(String, u16), Vec<Conn>>>,
    meta: RefCell<Option<Rc<Meta>>>,
    member: RefCell<Member>,
    /// Whether a poll or settle is under way: a second, from work that
    /// overlaps it, reads nothing.
    busy: Cell<bool>,
    ask_ms: u64,
}

impl std::fmt::Debug for Kafka {
    /// Never its credential.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kafka")
            .field("topic", &self.settings.topic)
            .field("group", &self.settings.group)
            .finish_non_exhaustive()
    }
}

impl Kafka {
    /// The connection `settings` describe, over `transport`. Nothing
    /// connects until it is first asked.
    pub fn new(settings: Settings, transport: Rc<dyn Transport>) -> Kafka {
        Kafka {
            transport,
            settings,
            idle: RefCell::new(BTreeMap::new()),
            meta: RefCell::new(None),
            member: RefCell::new(Member {
                generation: -1,
                ..Member::default()
            }),
            busy: Cell::new(false),
            ask_ms: ASK_MS,
        }
    }

    /// The same, waiting `millis` for each answer.
    pub fn waiting(mut self, millis: u64) -> Kafka {
        self.ask_ms = millis;
        self
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Whether it reads its topic as a group's member: a connection with
    /// a `group:`.
    pub fn consumes(&self) -> bool {
        self.settings.group.is_some()
    }

    /// Opens a connection to `host:port`, secured and signed in.
    async fn open(&self, host: &str, port: u16) -> Result<Conn, Error> {
        let endpoint = Endpoint::Tcp {
            host: host.to_string(),
            port,
        };
        let place = format!("{host}:{port}");
        let stream = match within(
            &*self.transport,
            self.ask_ms,
            self.transport.connect(&endpoint),
        )
        .await
        {
            None => return Err(Error::TimedOut),
            Some(Err(_)) => return Err(Error::Unreachable(place)),
            Some(Ok(stream)) => stream,
        };
        let trust = match &self.settings.security {
            Security::Plain => None,
            Security::Roots if this_machine(host) => None,
            Security::Roots => Some(Trust::Roots),
            Security::Authorities(authorities) => Some(Trust::Authorities(authorities)),
        };
        let secured = trust.is_some();
        let stream = match trust {
            None => stream,
            Some(trust) => {
                match within(
                    &*self.transport,
                    self.ask_ms,
                    self.transport
                        .upgrade(stream, host.trim_matches(['[', ']']), trust),
                )
                .await
                {
                    None => return Err(Error::TimedOut),
                    Some(Ok(stream)) => stream,
                    Some(Err(error))
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::InvalidData
                                | std::io::ErrorKind::InvalidInput
                                | std::io::ErrorKind::Unsupported
                        ) =>
                    {
                        return Err(Error::Insecure);
                    }
                    Some(Err(_)) => return Err(Error::Unreachable(place)),
                }
            }
        };
        let mut conn = Conn { stream, next: 1 };
        if let Some(credential) = &self.settings.credential {
            if credential.mechanism == SaslMechanism::Plain && !secured && !this_machine(host) {
                return Err(Error::Insecure);
            }
            match within(
                &*self.transport,
                self.ask_ms,
                self.sign_in(&mut conn, credential),
            )
            .await
            {
                None => return Err(Error::TimedOut),
                Some(result) => result?,
            }
        }
        Ok(conn)
    }

    /// Signs `conn` in with `credential`.
    async fn sign_in(&self, conn: &mut Conn, credential: &Credential) -> Result<(), Error> {
        let mechanism = sasl::name(credential.mechanism);
        let answer = conn
            .ask(Api::SaslHandshake, &wire::sasl_handshake_request(mechanism))
            .await?;
        let (error, _) = wire::read_sasl_handshake(&answer)?;
        if error != code::NONE {
            return Err(Error::SignIn("the broker doesn't take this SASL mechanism"));
        }
        let authenticate = |error: i16| {
            if error == code::NONE {
                Ok(())
            } else {
                Err(Error::SignIn("the broker refused the credential"))
            }
        };
        match sasl::Hash::of(credential.mechanism) {
            None => {
                let message = sasl::plain(&credential.username, &credential.password);
                let answer = conn
                    .ask(
                        Api::SaslAuthenticate,
                        &wire::sasl_authenticate_request(&message),
                    )
                    .await?;
                authenticate(wire::read_sasl_authenticate(&answer)?.0)
            }
            Some(hash) => {
                let mut random = [0u8; 24];
                if !self.transport.random(&mut random) {
                    return Err(Error::SignIn("this host gives no random bytes for a nonce"));
                }
                let mut scram =
                    sasl::Scram::new(hash, &credential.username, &credential.password, &random);
                let answer = conn
                    .ask(
                        Api::SaslAuthenticate,
                        &wire::sasl_authenticate_request(&scram.first()),
                    )
                    .await?;
                let (error, server_first) = wire::read_sasl_authenticate(&answer)?;
                authenticate(error)?;
                let last = scram.answer(&server_first)?;
                let answer = conn
                    .ask(
                        Api::SaslAuthenticate,
                        &wire::sasl_authenticate_request(&last),
                    )
                    .await?;
                let (error, server_final) = wire::read_sasl_authenticate(&answer)?;
                authenticate(error)?;
                scram.verify(&server_final)?;
                Ok(())
            }
        }
    }

    /// Sends `body` as `api`'s request to `broker`, over a connection kept
    /// from before or opened now, waiting `millis` for the answer. A kept
    /// connection the broker has since closed, as it closes idle ones, is
    /// given up for a new one and the request sent once more: every
    /// request the driver makes is safe to repeat, a published record
    /// carrying its event's id.
    async fn request(
        &self,
        broker: &(String, u16),
        api: Api,
        body: &[u8],
        millis: u64,
    ) -> Result<Vec<u8>, Error> {
        loop {
            let kept = self.idle.borrow_mut().get_mut(broker).and_then(Vec::pop);
            let was_kept = kept.is_some();
            let mut conn = match kept {
                Some(conn) => conn,
                None => self.open(&broker.0, broker.1).await?,
            };
            match within(&*self.transport, millis, conn.ask(api, body)).await {
                None => return Err(Error::TimedOut),
                Some(Err(Error::Unreachable(_) | Error::Lost)) if was_kept => continue,
                Some(Err(error)) => return Err(error),
                Some(Ok(answer)) => {
                    self.idle
                        .borrow_mut()
                        .entry(broker.clone())
                        .or_default()
                        .push(conn);
                    return Ok(answer);
                }
            }
        }
    }

    /// `body` as `api`'s request to each bootstrap broker in turn, until
    /// one answers.
    async fn bootstrap(&self, api: Api, body: &[u8]) -> Result<Vec<u8>, Error> {
        let mut last = Error::Unreachable("no broker".into());
        for broker in &self.settings.brokers {
            let at = (broker.host.clone(), broker.port);
            match self.request(&at, api, body, self.ask_ms).await {
                Ok(answer) => return Ok(answer),
                // A credential or certificate refused is refused by every
                // broker alike.
                Err(error @ (Error::SignIn(_) | Error::Insecure)) => return Err(error),
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    /// The topic's partitions and leaders, asked again when `fresh`.
    async fn metadata(&self, fresh: bool) -> Result<Rc<Meta>, Error> {
        if !fresh && let Some(meta) = &*self.meta.borrow() {
            return Ok(Rc::clone(meta));
        }
        let answer = self
            .bootstrap(Api::Metadata, &wire::metadata_request(&self.settings.topic))
            .await?;
        let read = wire::read_metadata(&answer, &self.settings.topic)?;
        if read.topic_error != code::NONE {
            return Err(Error::Refused(read.topic_error));
        }
        if read.partitions.is_empty() {
            return Err(Error::Refused(code::UNKNOWN_TOPIC_OR_PARTITION));
        }
        let meta = Rc::new(Meta {
            brokers: read
                .brokers
                .into_iter()
                .map(|(node, host, port)| (node, (host, port)))
                .collect(),
            partitions: read
                .partitions
                .iter()
                .map(|partition| (partition.partition, partition.leader))
                .collect(),
        });
        *self.meta.borrow_mut() = Some(Rc::clone(&meta));
        Ok(meta)
    }

    /// Forgets the topic's leaders, so the next request asks again.
    fn forget_leaders(&self) {
        *self.meta.borrow_mut() = None;
    }

    /// Publishes `published` at `now`: one record keyed by its id to the
    /// partition its key places it in.
    pub async fn publish(&self, published: &Published, now: i64) -> Result<(), Error> {
        let meta = self.metadata(false).await?;
        let place = wire::partition_of(published.id.as_bytes(), meta.partitions.len());
        let (partition, _) = meta
            .partitions
            .get(place)
            .copied()
            .ok_or(Error::Refused(code::UNKNOWN_TOPIC_OR_PARTITION))?;
        let Some(leader) = meta.leader(partition) else {
            self.forget_leaders();
            return Err(Error::Refused(code::LEADER_NOT_AVAILABLE));
        };
        let mut headers = vec![("content-type".to_string(), b"application/json".to_vec())];
        if let Some(traceparent) = &published.traceparent {
            headers.push(("traceparent".to_string(), traceparent.as_bytes().to_vec()));
        }
        let record = wire::Record {
            key: Some(published.id.as_bytes().to_vec()),
            value: Some(published.body.as_bytes().to_vec()),
            headers,
        };
        let batch = wire::batch(&[record], now, wire::Compression::None, None);
        let body =
            wire::produce_request(&self.settings.topic, partition, &batch, PRODUCE_TIMEOUT_MS);
        let millis = self.ask_ms + u64::try_from(PRODUCE_TIMEOUT_MS).unwrap_or(0);
        let answer = match self.request(&leader, Api::Produce, &body, millis).await {
            Ok(answer) => answer,
            Err(error) => {
                self.forget_leaders();
                return Err(error);
            }
        };
        match wire::read_produce(&answer)? {
            code::NONE => Ok(()),
            error => {
                if matches!(
                    error,
                    code::NOT_LEADER_OR_FOLLOWER
                        | code::LEADER_NOT_AVAILABLE
                        | code::UNKNOWN_TOPIC_OR_PARTITION
                ) {
                    self.forget_leaders();
                }
                Err(Error::Refused(error))
            }
        }
    }

    // --- The consumer -------------------------------------------------------

    fn group(&self) -> Result<&str, Error> {
        self.settings
            .group
            .as_deref()
            .ok_or(Error::Unreadable("a connection with no `group:`"))
    }

    /// The group's coordinator, found when it isn't known.
    async fn coordinator(&self) -> Result<(String, u16), Error> {
        if let Some(known) = &self.member.borrow().coordinator {
            return Ok(known.clone());
        }
        let answer = self
            .bootstrap(
                Api::FindCoordinator,
                &wire::find_coordinator_request(self.group()?),
            )
            .await?;
        let (error, host, port) = wire::read_find_coordinator(&answer)?;
        if error != code::NONE {
            return Err(Error::Refused(error));
        }
        let found = (host, port);
        self.member.borrow_mut().coordinator = Some(found.clone());
        Ok(found)
    }

    /// `body` as `api`'s request to the coordinator, which is forgotten
    /// when it is no longer the group's.
    async fn to_coordinator(&self, api: Api, body: &[u8], millis: u64) -> Result<Vec<u8>, Error> {
        let coordinator = self.coordinator().await?;
        match self.request(&coordinator, api, body, millis).await {
            Ok(answer) => Ok(answer),
            Err(error) => {
                self.member.borrow_mut().coordinator = None;
                Err(error)
            }
        }
    }

    /// Notes a group error: a coordinator that moved is forgotten, and a
    /// member the group no longer knows, or whose generation passed,
    /// joins again.
    fn group_error(&self, error: i16) -> Error {
        let mut member = self.member.borrow_mut();
        match error {
            code::NOT_COORDINATOR | code::COORDINATOR_NOT_AVAILABLE => member.coordinator = None,
            code::UNKNOWN_MEMBER_ID => {
                member.id.clear();
                member.joined = false;
            }
            code::ILLEGAL_GENERATION | code::REBALANCE_IN_PROGRESS => member.joined = false,
            _ => {}
        }
        Error::Refused(error)
    }

    /// Joins the group, takes the partitions it hands out, and finds where
    /// to read each from.
    async fn join(&self) -> Result<(), Error> {
        let group = self.group()?.to_string();
        let topic = self.settings.topic.clone();
        let id = self.member.borrow().id.clone();
        let millis = self.ask_ms + u64::try_from(REBALANCE_MS).unwrap_or(0);
        let answer = self
            .to_coordinator(
                Api::JoinGroup,
                &wire::join_group_request(&group, SESSION_MS, REBALANCE_MS, &id, &topic),
                millis,
            )
            .await?;
        let joined = wire::read_join_group(&answer)?;
        if joined.error != code::NONE {
            return Err(self.group_error(joined.error));
        }
        {
            let mut member = self.member.borrow_mut();
            member.id = joined.member.clone();
            member.generation = joined.generation;
            member.joined = false;
        }
        let assignments = if joined.leader == joined.member {
            let meta = self.metadata(true).await?;
            let partitions: Vec<i32> = meta.partitions.iter().map(|(p, _)| *p).collect();
            let mut members: Vec<String> = joined
                .members
                .iter()
                .filter(|(_, subscription)| {
                    wire::read_subscription(subscription)
                        .is_ok_and(|topics| topics.contains(&topic))
                })
                .map(|(member, _)| member.clone())
                .collect();
            members.sort();
            range(&members, &partitions)
                .into_iter()
                .map(|(member, partitions)| (member, wire::assignment(&topic, &partitions)))
                .collect()
        } else {
            Vec::new()
        };
        let answer = self
            .to_coordinator(
                Api::SyncGroup,
                &wire::sync_group_request(&group, joined.generation, &joined.member, &assignments),
                millis,
            )
            .await?;
        let (error, assignment) = wire::read_sync_group(&answer)?;
        if error != code::NONE {
            return Err(self.group_error(error));
        }
        let partitions = wire::read_assignment(&assignment, &topic)?;
        let mut positions = BTreeMap::new();
        if !partitions.is_empty() {
            let answer = self
                .to_coordinator(
                    Api::OffsetFetch,
                    &wire::offset_fetch_request(&group, &topic, &partitions),
                    self.ask_ms,
                )
                .await?;
            let mut unset = Vec::new();
            for (partition, offset, error) in wire::read_offset_fetch(&answer)? {
                if error != code::NONE {
                    return Err(self.group_error(error));
                }
                if offset >= 0 {
                    positions.insert(partition, offset);
                } else {
                    unset.push(partition);
                }
            }
            for partition in &partitions {
                if !positions.contains_key(partition) && !unset.contains(partition) {
                    unset.push(*partition);
                }
            }
            for (partition, offset) in self.earliest(&unset).await? {
                positions.insert(partition, offset);
            }
        }
        let mut member = self.member.borrow_mut();
        member.partitions = partitions;
        member.positions = positions;
        member.buffered.clear();
        member.outstanding.clear();
        member.joined = true;
        member.heartbeat_at = self.transport.now_ms();
        Ok(())
    }

    /// The earliest offset Kafka keeps of each of `partitions`.
    async fn earliest(&self, partitions: &[i32]) -> Result<Vec<(i32, i64)>, Error> {
        if partitions.is_empty() {
            return Ok(Vec::new());
        }
        let meta = self.metadata(false).await?;
        let mut by_leader: BTreeMap<(String, u16), Vec<i32>> = BTreeMap::new();
        for partition in partitions {
            let Some(leader) = meta.leader(*partition) else {
                self.forget_leaders();
                return Err(Error::Refused(code::LEADER_NOT_AVAILABLE));
            };
            by_leader.entry(leader).or_default().push(*partition);
        }
        let mut out = Vec::new();
        for (leader, partitions) in by_leader {
            let answer = self
                .request(
                    &leader,
                    Api::ListOffsets,
                    &wire::list_offsets_request(&self.settings.topic, &partitions),
                    self.ask_ms,
                )
                .await?;
            for (partition, error, offset) in wire::read_list_offsets(&answer)? {
                if error != code::NONE {
                    self.forget_leaders();
                    return Err(Error::Refused(error));
                }
                out.push((partition, offset));
            }
        }
        Ok(out)
    }

    /// Keeps the membership alive, joining again when the group asks.
    async fn stay(&self) -> Result<(), Error> {
        let (joined, due, group, generation, id) = {
            let member = self.member.borrow();
            let now = self.transport.now_ms();
            let due = match (member.heartbeat_at, now) {
                (Some(at), Some(now)) => now.saturating_sub(at) >= HEARTBEAT_MS,
                _ => true,
            };
            (
                member.joined,
                due,
                self.group()?.to_string(),
                member.generation,
                member.id.clone(),
            )
        };
        if !joined {
            // A group that rebalanced as this member joined, or forgot it,
            // is joined once more at once.
            return match self.join().await {
                Err(Error::Refused(
                    code::UNKNOWN_MEMBER_ID
                    | code::REBALANCE_IN_PROGRESS
                    | code::ILLEGAL_GENERATION,
                )) => self.join().await,
                other => other,
            };
        }
        if !due {
            return Ok(());
        }
        let answer = self
            .to_coordinator(
                Api::Heartbeat,
                &wire::heartbeat_request(&group, generation, &id),
                self.ask_ms,
            )
            .await?;
        match wire::read_throttled_error(&answer)? {
            code::NONE => {
                self.member.borrow_mut().heartbeat_at = self.transport.now_ms();
                Ok(())
            }
            error => {
                let error = self.group_error(error);
                if self.member.borrow().joined {
                    Err(error)
                } else {
                    self.join().await
                }
            }
        }
    }

    /// Fetches what each partition holds past its position into the
    /// buffer.
    async fn fill(&self) -> Result<(), Error> {
        let (partitions, positions) = {
            let member = self.member.borrow();
            (member.partitions.clone(), member.positions.clone())
        };
        if partitions.is_empty() {
            return Ok(());
        }
        let meta = self.metadata(false).await?;
        let mut by_leader: BTreeMap<(String, u16), Vec<(i32, i64)>> = BTreeMap::new();
        for partition in partitions {
            let Some(position) = positions.get(&partition).copied() else {
                continue;
            };
            let Some(leader) = meta.leader(partition) else {
                self.forget_leaders();
                return Err(Error::Refused(code::LEADER_NOT_AVAILABLE));
            };
            by_leader
                .entry(leader)
                .or_default()
                .push((partition, position));
        }
        for (leader, wanted) in by_leader {
            let body = wire::fetch_request(&self.settings.topic, &wanted, 0, PARTITION_MAX_BYTES);
            let answer = match self.request(&leader, Api::Fetch, &body, self.ask_ms).await {
                Ok(answer) => answer,
                Err(error) => {
                    self.forget_leaders();
                    return Err(error);
                }
            };
            for fetched in wire::read_fetch(&answer)? {
                let Some(from) = wanted
                    .iter()
                    .find(|(partition, _)| *partition == fetched.partition)
                    .map(|(_, offset)| *offset)
                else {
                    continue;
                };
                match fetched.error {
                    code::NONE => {}
                    code::OFFSET_OUT_OF_RANGE => {
                        for (partition, offset) in self.earliest(&[fetched.partition]).await? {
                            self.member.borrow_mut().positions.insert(partition, offset);
                        }
                        continue;
                    }
                    error => {
                        self.forget_leaders();
                        return Err(Error::Refused(error));
                    }
                }
                let batches = wire::read_batches(&fetched.records)?;
                let next = batches
                    .iter()
                    .map(|(header, _)| header.last_offset.saturating_add(1))
                    .max();
                let records = wire::committed(batches, &fetched.aborted, from);
                let mut member = self.member.borrow_mut();
                for record in records {
                    member.buffered.push_back(Polled {
                        body: String::from_utf8_lossy(&record.value.unwrap_or_default())
                            .into_owned(),
                        partition: fetched.partition,
                        offset: record.offset,
                    });
                }
                if let Some(next) = next.filter(|next| *next > from) {
                    member.positions.insert(fetched.partition, next);
                }
            }
        }
        Ok(())
    }

    /// Up to `max` messages, after joining or heartbeating.
    pub async fn poll_messages(&self, max: usize) -> Result<Vec<Polled>, Error> {
        // Messages handed out and never settled are read again.
        let unsettled = std::mem::take(&mut self.member.borrow_mut().outstanding);
        if !unsettled.is_empty() {
            self.rewind(&unsettled);
        }
        self.stay().await?;
        if self.member.borrow().buffered.is_empty() {
            self.fill().await?;
        }
        let mut member = self.member.borrow_mut();
        let take = max.min(member.buffered.len());
        let out: Vec<Polled> = member.buffered.drain(..take).collect();
        member.outstanding = out
            .iter()
            .map(|polled| (polled.partition, polled.offset))
            .collect();
        Ok(out)
    }

    /// Reads each partition again from the earliest of `from`'s offsets.
    fn rewind(&self, from: &[(i32, i64)]) {
        let mut member = self.member.borrow_mut();
        let mut earliest: BTreeMap<i32, i64> = BTreeMap::new();
        for (partition, offset) in from {
            let entry = earliest.entry(*partition).or_insert(*offset);
            *entry = (*entry).min(*offset);
        }
        for (partition, offset) in earliest {
            member.positions.insert(partition, offset);
            member
                .buffered
                .retain(|polled| polled.partition != partition);
        }
    }

    /// Commits each partition past what was acknowledged, and reads again
    /// from the first that wasn't.
    pub async fn settle_messages(&self, settled: &[Settled]) -> Result<(), Error> {
        self.member.borrow_mut().outstanding.clear();
        let mut first_left: BTreeMap<i32, i64> = BTreeMap::new();
        for one in settled.iter().filter(|one| !one.acknowledged) {
            let entry = first_left.entry(one.partition).or_insert(one.offset);
            *entry = (*entry).min(one.offset);
        }
        let mut commit: BTreeMap<i32, i64> = BTreeMap::new();
        for one in settled.iter().filter(|one| one.acknowledged) {
            if first_left
                .get(&one.partition)
                .is_some_and(|left| one.offset > *left)
            {
                continue;
            }
            let next = one.offset.saturating_add(1);
            let entry = commit.entry(one.partition).or_insert(next);
            *entry = (*entry).max(next);
        }
        let left: Vec<(i32, i64)> = first_left.into_iter().collect();
        self.rewind(&left);
        if commit.is_empty() {
            return Ok(());
        }
        let (group, generation, id) = {
            let member = self.member.borrow();
            (
                self.group()?.to_string(),
                member.generation,
                member.id.clone(),
            )
        };
        let offsets: Vec<(i32, i64)> = commit.into_iter().collect();
        let answer = self
            .to_coordinator(
                Api::OffsetCommit,
                &wire::offset_commit_request(
                    &group,
                    generation,
                    &id,
                    &self.settings.topic,
                    &offsets,
                ),
                self.ask_ms,
            )
            .await?;
        match wire::read_offset_commit(&answer)? {
            code::NONE => Ok(()),
            error => Err(self.group_error(error)),
        }
    }
}

/// Kafka's `range` assignor for one topic: `members` sorted, each given a
/// run of `partitions` in order, the first ones one more when they don't
/// divide evenly.
pub fn range(members: &[String], partitions: &[i32]) -> Vec<(String, Vec<i32>)> {
    let count = members.len().max(1);
    let each = partitions.len() / count;
    let extra = partitions.len() % count;
    let mut at = 0;
    members
        .iter()
        .enumerate()
        .map(|(place, member)| {
            let take = each + usize::from(place < extra);
            let given = partitions.get(at..at + take).unwrap_or_default().to_vec();
            at += take;
            (member.clone(), given)
        })
        .collect()
}

/// The answer a publish call gets for what the broker said.
pub fn answer(result: Result<(), Error>) -> Answer {
    match result {
        Ok(()) => Answer::Value(jadpo_value::Value::Unit),
        Err(Error::Unreachable(_)) => Answer::Unavailable,
        Err(Error::Lost | Error::Unreadable(_)) => Answer::Unknown,
        Err(Error::TimedOut) => Answer::TimedOut,
        Err(Error::SignIn(_) | Error::Insecure) => Answer::Misconfigured,
        Err(Error::Refused(error)) if code::misconfigured(error) => Answer::Misconfigured,
        Err(Error::Refused(error)) if code::retriable(error) => Answer::Unavailable,
        Err(Error::Refused(_)) => Answer::Failed(REFUSED.to_string()),
    }
}

impl Capability for Kafka {
    fn call<'a>(&'a self, call: &'a Call) -> LocalFuture<'a, Answer> {
        Box::pin(async move {
            let published = match (call.operation.as_str(), Published::from_value(&call.input)) {
                (jadpo_std::publishing::PUBLISH, Some(published)) => published,
                _ => return Answer::Misconfigured,
            };
            let now = self.transport.now_ms().unwrap_or(0);
            answer(self.publish(&published, now).await)
        })
    }
}

impl Consumer for Kafka {
    fn poll(&self, max: usize) -> LocalFuture<'_, Result<Vec<Polled>, String>> {
        Box::pin(async move {
            if self.busy.replace(true) {
                return Ok(Vec::new());
            }
            let polled = self.poll_messages(max).await;
            self.busy.set(false);
            polled.map_err(|error| error.to_string())
        })
    }

    fn settle<'a>(&'a self, settled: &'a [Settled]) -> LocalFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if self.busy.replace(true) {
                return Ok(());
            }
            let done = self.settle_messages(settled).await;
            self.busy.set(false);
            done.map_err(|error| error.to_string())
        })
    }
}
