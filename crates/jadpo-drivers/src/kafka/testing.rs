//! What tests reach Kafka through (chunk L2g), never built into a
//! deployable: the `kafka-testing` feature, which only tests turn on.
//!
//! - [`Double`]: an in-process stand-in for a one-broker Kafka cluster,
//!   answering the requests the driver sends, at the versions it sends
//!   them, as Kafka does: topics and their partitions, record batches
//!   appended and fetched by offset, transactions aborted, consumer
//!   groups with generations, rebalances and committed offsets, and SASL's
//!   PLAIN and SCRAM. A rebalance completes as soon as a member joins: the
//!   first to join a generation leads it, and a member of an older one is
//!   told to join again.
//! - [`TcpDouble`]: the double on a port of this machine, each connection
//!   on a thread of its own, for a deployable or a test's host to reach.
//! - [`real`]: a real broker, when the run names one in
//!   `JADPO_TEST_KAFKA_URL` (`host:port`, plain TCP, no credential). A run
//!   without it says so on a `skipped:` line.

// Test support, which only tests build: a broken double or a missing
// broker should stop the test that reached it.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;

use jadpo_std::SaslMechanism;

use super::sasl::{self, Hash};
use super::wire::{self, Api, Compression, Reader, Record, Writer, code};

/// The variable that names the run's real broker.
pub const KAFKA_URL_VARIABLE: &str = "JADPO_TEST_KAFKA_URL";

/// One partition's log.
#[derive(Clone, Debug, Default)]
struct Log {
    /// Each batch as appended, its base offset set.
    batches: Vec<(i64, i64, Vec<u8>)>,
    next: i64,
    /// The earliest offset still kept.
    start: i64,
    aborted: Vec<(i64, i64)>,
}

/// One member of a group.
#[derive(Clone, Debug)]
struct GroupMember {
    id: String,
    subscription: Vec<u8>,
    /// The generation it last joined.
    joined: i32,
}

/// A consumer group.
#[derive(Clone, Debug, Default)]
struct Group {
    generation: i32,
    members: Vec<GroupMember>,
    leader: Option<String>,
    assignments: BTreeMap<String, Vec<u8>>,
    committed: BTreeMap<(String, i32), i64>,
    joined_ever: u32,
}

impl Group {
    fn changed(&mut self) {
        self.generation += 1;
        self.leader = None;
        self.assignments.clear();
    }
}

/// One connection's state: whether it has signed in, and its SCRAM
/// conversation so far.
#[derive(Clone, Debug, Default)]
pub struct Session {
    signed_in: bool,
    handshake: Option<String>,
    scram: Option<(String, String)>,
}

/// A stand-in one-broker Kafka cluster.
#[derive(Clone, Debug)]
pub struct Double {
    /// Where it says its one broker, node 0, is.
    pub host: String,
    pub port: u16,
    topics: BTreeMap<String, Vec<Log>>,
    groups: BTreeMap<String, Group>,
    credential: Option<(SaslMechanism, String, String)>,
    /// Each request's API, in order.
    pub seen: Vec<Api>,
    /// Each SASL mechanism a connection asked for.
    pub mechanisms: Vec<String>,
    members_made: u32,
}

impl Default for Double {
    fn default() -> Double {
        Double::new()
    }
}

impl Double {
    /// A cluster with no topics, everyone signed in.
    pub fn new() -> Double {
        Double {
            host: "localhost".into(),
            port: 9092,
            topics: BTreeMap::new(),
            groups: BTreeMap::new(),
            credential: None,
            seen: Vec::new(),
            mechanisms: Vec::new(),
            members_made: 0,
        }
    }

    /// The same, with `topic` holding `partitions` partitions.
    pub fn with_topic(mut self, topic: &str, partitions: usize) -> Double {
        self.topics
            .insert(topic.to_string(), vec![Log::default(); partitions]);
        self
    }

    /// The same, taking only `username` and `password` by `mechanism`.
    pub fn signing_in(
        mut self,
        mechanism: SaslMechanism,
        username: &str,
        password: &str,
    ) -> Double {
        self.credential = Some((mechanism, username.into(), password.into()));
        self
    }

    /// Appends `values` to `topic`'s `partition` as one batch in
    /// `compression`, as another producer would: each value a record.
    pub fn send(&mut self, topic: &str, partition: i32, values: &[&str], compression: Compression) {
        let records: Vec<Record> = values
            .iter()
            .map(|value| Record {
                key: None,
                value: Some(value.as_bytes().to_vec()),
                headers: Vec::new(),
            })
            .collect();
        let batch = wire::batch(&records, 0, compression, None);
        self.append(topic, partition, batch).unwrap();
    }

    /// Appends `values` as one transaction of producer `producer`,
    /// aborted, and its abort marker after it.
    pub fn send_aborted(&mut self, topic: &str, partition: i32, producer: i64, values: &[&str]) {
        let records: Vec<Record> = values
            .iter()
            .map(|value| Record {
                key: None,
                value: Some(value.as_bytes().to_vec()),
                headers: Vec::new(),
            })
            .collect();
        let first = self.topics[topic][partition as usize].next;
        let batch = wire::batch(
            &records,
            0,
            Compression::None,
            Some((producer, true, false)),
        );
        self.append(topic, partition, batch).unwrap();
        let marker = Record {
            key: Some([0i16.to_be_bytes(), 0i16.to_be_bytes()].concat()),
            value: Some(Vec::new()),
            headers: Vec::new(),
        };
        let batch = wire::batch(
            &[marker],
            0,
            Compression::None,
            Some((producer, true, true)),
        );
        self.append(topic, partition, batch).unwrap();
        self.topics.get_mut(topic).unwrap()[partition as usize]
            .aborted
            .push((producer, first));
    }

    /// Forgets `topic`'s `partition` before `offset`, as retention would.
    pub fn truncate(&mut self, topic: &str, partition: i32, offset: i64) {
        let log = &mut self.topics.get_mut(topic).unwrap()[partition as usize];
        log.start = offset;
        log.batches.retain(|(_, last, _)| *last >= offset);
    }

    /// Every record `topic` holds, with its partition.
    pub fn records(&self, topic: &str) -> Vec<(i32, wire::ReadRecord)> {
        let mut out = Vec::new();
        for (partition, log) in self.topics.get(topic).into_iter().flatten().enumerate() {
            for (_, _, batch) in &log.batches {
                for (_, records) in wire::read_batches(batch).unwrap() {
                    for record in records {
                        out.push((partition as i32, record));
                    }
                }
            }
        }
        out
    }

    /// `group`'s committed offsets of `topic`, by partition.
    pub fn committed(&self, group: &str, topic: &str) -> BTreeMap<i32, i64> {
        self.groups
            .get(group)
            .map(|group| {
                group
                    .committed
                    .iter()
                    .filter(|((name, _), _)| name == topic)
                    .map(|((_, partition), offset)| (*partition, *offset))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The ids of `group`'s members now.
    pub fn members(&self, group: &str) -> Vec<String> {
        self.groups
            .get(group)
            .map(|group| {
                group
                    .members
                    .iter()
                    .map(|member| member.id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Drops `member` from `group`, as a lapsed session does.
    pub fn expire(&mut self, group: &str, member: &str) {
        let group = self.groups.get_mut(group).unwrap();
        group.members.retain(|known| known.id != member);
        group.changed();
    }

    fn append(&mut self, topic: &str, partition: i32, mut batch: Vec<u8>) -> Result<i64, i16> {
        let read = wire::read_batches(&batch).map_err(|_| code::CORRUPT_MESSAGE)?;
        let Some((header, _)) = read.first() else {
            return Err(code::CORRUPT_MESSAGE);
        };
        let count = header.last_offset - header.base_offset + 1;
        let log = self
            .topics
            .get_mut(topic)
            .and_then(|logs| logs.get_mut(usize::try_from(partition).ok()?))
            .ok_or(code::UNKNOWN_TOPIC_OR_PARTITION)?;
        let base = log.next;
        wire::set_base_offset(&mut batch, base);
        log.next += count;
        log.batches.push((base, base + count - 1, batch));
        Ok(base)
    }

    /// Splits whole requests, each with its size, off the front of
    /// `input`.
    pub fn frames(input: &mut Vec<u8>) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            if input.len() < 4 {
                return out;
            }
            let size = i32::from_be_bytes([input[0], input[1], input[2], input[3]]) as usize;
            if input.len() < 4 + size {
                return out;
            }
            out.push(input[4..4 + size].to_vec());
            input.drain(..4 + size);
        }
    }

    /// Its answer to `request`, one whole request `session` sent, with
    /// its size; `None` when it closes the connection instead, as Kafka
    /// does for a request before signing in, or a sign-in refused.
    pub fn answer(&mut self, session: &mut Session, request: &[u8]) -> Option<Vec<u8>> {
        let mut r = Reader::new(request);
        let key = r.i16().ok()?;
        let version = r.i16().ok()?;
        let correlation = r.i32().ok()?;
        let _client = r.nullable_string().ok()?;
        let api = Api::from_key(key)?;
        if version != api.version() {
            panic!(
                "the double takes {api:?} at version {}, not {version}",
                api.version()
            );
        }
        self.seen.push(api);
        let body = r.rest();
        let signing = matches!(api, Api::SaslHandshake | Api::SaslAuthenticate);
        if self.credential.is_some() && !session.signed_in && !signing {
            return None;
        }
        let answer = match api {
            Api::SaslHandshake => self.handshake(session, body),
            Api::SaslAuthenticate => self.authenticate(session, body)?,
            Api::Metadata => self.metadata(body),
            Api::Produce => self.produce(body),
            Api::Fetch => self.fetch(body),
            Api::ListOffsets => self.list_offsets(body),
            Api::FindCoordinator => {
                let mut w = Writer::new();
                w.i32(0)
                    .i16(code::NONE)
                    .nullable_string(None)
                    .i32(0)
                    .string(&self.host)
                    .i32(i32::from(self.port));
                w.bytes
            }
            Api::JoinGroup => self.join_group(body),
            Api::SyncGroup => self.sync_group(body),
            Api::Heartbeat => self.heartbeat(body),
            Api::LeaveGroup => self.leave_group(body),
            Api::OffsetCommit => self.offset_commit(body),
            Api::OffsetFetch => self.offset_fetch(body),
        };
        let mut out = Writer::new();
        out.i32((answer.len() + 4) as i32).i32(correlation);
        out.bytes.extend(answer);
        Some(out.bytes)
    }

    fn handshake(&mut self, session: &mut Session, body: &[u8]) -> Vec<u8> {
        let mechanism = Reader::new(body).string().unwrap();
        self.mechanisms.push(mechanism.clone());
        let taken = self
            .credential
            .as_ref()
            .map(|(mechanism, _, _)| sasl::name(*mechanism).to_string());
        let mut w = Writer::new();
        if taken.as_deref() == Some(mechanism.as_str()) {
            session.handshake = Some(mechanism);
            w.i16(code::NONE);
        } else {
            w.i16(code::UNSUPPORTED_SASL_MECHANISM);
        }
        match &taken {
            Some(name) => {
                w.count(1).string(name);
            }
            None => {
                w.count(0);
            }
        }
        w.bytes
    }

    fn authenticate(&mut self, session: &mut Session, body: &[u8]) -> Option<Vec<u8>> {
        let given = Reader::new(body).bytes().unwrap();
        let (mechanism, username, password) = self.credential.clone()?;
        session.handshake.as_ref()?;
        let refused = || {
            let mut w = Writer::new();
            w.i16(code::SASL_AUTHENTICATION_FAILED)
                .nullable_string(Some("Authentication failed"))
                .bytes(&[]);
            Some(w.bytes)
        };
        let ok = |bytes: &[u8]| {
            let mut w = Writer::new();
            w.i16(code::NONE).nullable_string(None).bytes(bytes);
            Some(w.bytes)
        };
        let Some(hash) = Hash::of(mechanism) else {
            if given == sasl::plain(&username, &password) {
                session.signed_in = true;
                return ok(&[]);
            }
            return refused();
        };
        let text = String::from_utf8(given).ok()?;
        let salt = b"jadpo-double-salt".to_vec();
        match session.scram.take() {
            None => {
                let bare = text.strip_prefix("n,,")?.to_string();
                let user = bare.strip_prefix("n=")?.split(',').next()?.to_string();
                if user != sasl::escaped(&username) {
                    return refused();
                }
                let nonce = bare.split(",r=").nth(1)?.to_string();
                let server_first = format!(
                    "r={nonce}double{},s={},i=4096",
                    self.seen.len(),
                    jadpo_value::encoding::to_base64(&salt)
                );
                session.scram = Some((bare, server_first.clone()));
                ok(server_first.as_bytes())
            }
            Some((bare, server_first)) => {
                let (without_proof, proof) = text.rsplit_once(",p=")?;
                let proof = jadpo_value::encoding::from_base64(proof)?;
                let salted = hash.salted(password.as_bytes(), &salt, 4096);
                let client_key = hash.mac(&salted, &[b"Client Key"]);
                let stored = hash.digest(&client_key);
                let auth = format!("{bare},{server_first},{without_proof}");
                let signature = hash.mac(&stored, &[auth.as_bytes()]);
                let recovered: Vec<u8> = proof.iter().zip(&signature).map(|(p, s)| p ^ s).collect();
                if hash.digest(&recovered) != stored {
                    return refused();
                }
                let server_key = hash.mac(&salted, &[b"Server Key"]);
                let verifier = hash.mac(&server_key, &[auth.as_bytes()]);
                session.signed_in = true;
                ok(format!("v={}", jadpo_value::encoding::to_base64(&verifier)).as_bytes())
            }
        }
    }

    fn metadata(&self, body: &[u8]) -> Vec<u8> {
        let mut r = Reader::new(body);
        let mut names = Vec::new();
        for _ in 0..r.count().unwrap() {
            names.push(r.string().unwrap());
        }
        let mut w = Writer::new();
        w.i32(0)
            .count(1)
            .i32(0)
            .string(&self.host)
            .i32(i32::from(self.port))
            .nullable_string(None)
            .nullable_string(Some("jadpo-double"))
            .i32(0)
            .count(names.len());
        for name in &names {
            match self.topics.get(name) {
                Some(logs) => {
                    w.i16(code::NONE).string(name).bool(false).count(logs.len());
                    for partition in 0..logs.len() {
                        w.i16(code::NONE)
                            .i32(partition as i32)
                            .i32(0)
                            .count(1)
                            .i32(0)
                            .count(1)
                            .i32(0);
                    }
                }
                None => {
                    w.i16(code::UNKNOWN_TOPIC_OR_PARTITION)
                        .string(name)
                        .bool(false)
                        .count(0);
                }
            }
        }
        w.bytes
    }

    fn produce(&mut self, body: &[u8]) -> Vec<u8> {
        let mut r = Reader::new(body);
        let _transaction = r.nullable_string().unwrap();
        let acks = r.i16().unwrap();
        assert_eq!(acks, -1, "every replica in sync acknowledges");
        let _timeout = r.i32().unwrap();
        let mut w = Writer::new();
        let topics = r.count().unwrap();
        w.count(topics);
        for _ in 0..topics {
            let name = r.string().unwrap();
            w.string(&name);
            let partitions = r.count().unwrap();
            w.count(partitions);
            for _ in 0..partitions {
                let partition = r.i32().unwrap();
                let batch = r.nullable_bytes().unwrap().unwrap_or_default();
                let (error, base) = match self.append(&name, partition, batch) {
                    Ok(base) => (code::NONE, base),
                    Err(error) => (error, -1),
                };
                w.i32(partition).i16(error).i64(base).i64(-1);
            }
        }
        w.i32(0);
        w.bytes
    }

    fn fetch(&self, body: &[u8]) -> Vec<u8> {
        let mut r = Reader::new(body);
        let _replica = r.i32().unwrap();
        let _wait = r.i32().unwrap();
        let _min = r.i32().unwrap();
        let _max = r.i32().unwrap();
        assert_eq!(r.i8().unwrap(), 1, "only what transactions committed");
        let mut w = Writer::new();
        w.i32(0);
        let topics = r.count().unwrap();
        w.count(topics);
        for _ in 0..topics {
            let name = r.string().unwrap();
            w.string(&name);
            let partitions = r.count().unwrap();
            w.count(partitions);
            for _ in 0..partitions {
                let partition = r.i32().unwrap();
                let offset = r.i64().unwrap();
                let max = r.i32().unwrap() as usize;
                let log = self
                    .topics
                    .get(&name)
                    .and_then(|logs| logs.get(partition as usize));
                let Some(log) = log else {
                    w.i32(partition)
                        .i16(code::UNKNOWN_TOPIC_OR_PARTITION)
                        .i64(-1)
                        .i64(-1)
                        .i32(-1)
                        .nullable_bytes(None);
                    continue;
                };
                if offset < log.start || offset > log.next {
                    w.i32(partition)
                        .i16(code::OFFSET_OUT_OF_RANGE)
                        .i64(log.next)
                        .i64(log.next)
                        .i32(-1)
                        .nullable_bytes(None);
                    continue;
                }
                let mut records = Vec::new();
                for (_, last, batch) in &log.batches {
                    if *last < offset {
                        continue;
                    }
                    if !records.is_empty() && records.len() + batch.len() > max {
                        break;
                    }
                    records.extend_from_slice(batch);
                }
                w.i32(partition)
                    .i16(code::NONE)
                    .i64(log.next)
                    .i64(log.next)
                    .count(log.aborted.len());
                for (producer, first) in &log.aborted {
                    w.i64(*producer).i64(*first);
                }
                w.nullable_bytes(Some(&records));
            }
        }
        w.bytes
    }

    fn list_offsets(&self, body: &[u8]) -> Vec<u8> {
        let mut r = Reader::new(body);
        let _replica = r.i32().unwrap();
        let mut w = Writer::new();
        let topics = r.count().unwrap();
        w.count(topics);
        for _ in 0..topics {
            let name = r.string().unwrap();
            w.string(&name);
            let partitions = r.count().unwrap();
            w.count(partitions);
            for _ in 0..partitions {
                let partition = r.i32().unwrap();
                let time = r.i64().unwrap();
                match self
                    .topics
                    .get(&name)
                    .and_then(|logs| logs.get(partition as usize))
                {
                    Some(log) => {
                        let offset = if time == wire::EARLIEST {
                            log.start
                        } else {
                            log.next
                        };
                        w.i32(partition).i16(code::NONE).i64(-1).i64(offset);
                    }
                    None => {
                        w.i32(partition)
                            .i16(code::UNKNOWN_TOPIC_OR_PARTITION)
                            .i64(-1)
                            .i64(-1);
                    }
                }
            }
        }
        w.bytes
    }

    fn join_group(&mut self, body: &[u8]) -> Vec<u8> {
        let mut r = Reader::new(body);
        let name = r.string().unwrap();
        let session = r.i32().unwrap();
        let _rebalance = r.i32().unwrap();
        let mut id = r.string().unwrap();
        let protocol_type = r.string().unwrap();
        assert_eq!(protocol_type, wire::PROTOCOL_TYPE);
        let mut subscription = Vec::new();
        for _ in 0..r.count().unwrap() {
            let protocol = r.string().unwrap();
            let metadata = r.bytes().unwrap();
            if protocol == wire::ASSIGNOR {
                subscription = metadata;
            }
        }
        let refuse = |error: i16| {
            let mut w = Writer::new();
            w.i32(0)
                .i16(error)
                .i32(-1)
                .string("")
                .string("")
                .string("")
                .count(0);
            w.bytes
        };
        if !(6_000..=1_800_000).contains(&session) {
            return refuse(code::INVALID_SESSION_TIMEOUT);
        }
        let group = self.groups.entry(name).or_default();
        let known = group.members.iter().any(|member| member.id == id);
        if !id.is_empty() && !known {
            return refuse(code::UNKNOWN_MEMBER_ID);
        }
        if id.is_empty() {
            self.members_made += 1;
            id = format!("jadpo-{}", self.members_made);
            group.members.push(GroupMember {
                id: id.clone(),
                subscription: subscription.clone(),
                joined: -1,
            });
            group.joined_ever += 1;
            group.changed();
        }
        let generation = group.generation;
        let member = group
            .members
            .iter_mut()
            .find(|member| member.id == id)
            .unwrap();
        member.joined = generation;
        member.subscription = subscription;
        let leader = group.leader.get_or_insert_with(|| id.clone()).clone();
        let mut w = Writer::new();
        w.i32(0)
            .i16(code::NONE)
            .i32(generation)
            .string(wire::ASSIGNOR)
            .string(&leader)
            .string(&id);
        if leader == id {
            w.count(group.members.len());
            for member in &group.members {
                w.string(&member.id).bytes(&member.subscription);
            }
        } else {
            w.count(0);
        }
        w.bytes
    }

    fn sync_group(&mut self, body: &[u8]) -> Vec<u8> {
        let mut r = Reader::new(body);
        let name = r.string().unwrap();
        let generation = r.i32().unwrap();
        let id = r.string().unwrap();
        let mut given = BTreeMap::new();
        for _ in 0..r.count().unwrap() {
            let member = r.string().unwrap();
            let assignment = r.bytes().unwrap();
            given.insert(member, assignment);
        }
        let answer = |error: i16, assignment: &[u8]| {
            let mut w = Writer::new();
            w.i32(0).i16(error).bytes(assignment);
            w.bytes
        };
        let Some(group) = self.groups.get_mut(&name) else {
            return answer(code::UNKNOWN_MEMBER_ID, &[]);
        };
        if !group.members.iter().any(|member| member.id == id) {
            return answer(code::UNKNOWN_MEMBER_ID, &[]);
        }
        if generation != group.generation {
            return answer(code::ILLEGAL_GENERATION, &[]);
        }
        if group.leader.as_deref() == Some(id.as_str()) {
            group.assignments = given;
        }
        match group.assignments.get(&id) {
            Some(assignment) => answer(code::NONE, &assignment.clone()),
            None if group.assignments.is_empty() => answer(code::REBALANCE_IN_PROGRESS, &[]),
            None => answer(code::NONE, &[]),
        }
    }

    /// The error a request from `id` at `generation` of `name` gets.
    fn standing(&self, name: &str, generation: i32, id: &str) -> i16 {
        let Some(group) = self.groups.get(name) else {
            return code::UNKNOWN_MEMBER_ID;
        };
        let Some(member) = group.members.iter().find(|member| member.id == id) else {
            return code::UNKNOWN_MEMBER_ID;
        };
        if generation != group.generation {
            return code::ILLEGAL_GENERATION;
        }
        if member.joined != group.generation || group.assignments.is_empty() {
            return code::REBALANCE_IN_PROGRESS;
        }
        code::NONE
    }

    fn heartbeat(&self, body: &[u8]) -> Vec<u8> {
        let mut r = Reader::new(body);
        let name = r.string().unwrap();
        let generation = r.i32().unwrap();
        let id = r.string().unwrap();
        let error = match self.standing(&name, generation, &id) {
            code::ILLEGAL_GENERATION => code::REBALANCE_IN_PROGRESS,
            other => other,
        };
        let mut w = Writer::new();
        w.i32(0).i16(error);
        w.bytes
    }

    fn leave_group(&mut self, body: &[u8]) -> Vec<u8> {
        let mut r = Reader::new(body);
        let name = r.string().unwrap();
        let id = r.string().unwrap();
        if let Some(group) = self.groups.get_mut(&name) {
            group.members.retain(|member| member.id != id);
            group.changed();
        }
        let mut w = Writer::new();
        w.i32(0).i16(code::NONE);
        w.bytes
    }

    fn offset_commit(&mut self, body: &[u8]) -> Vec<u8> {
        let mut r = Reader::new(body);
        let name = r.string().unwrap();
        let generation = r.i32().unwrap();
        let id = r.string().unwrap();
        let _retention = r.i64().unwrap();
        let error = match self.standing(&name, generation, &id) {
            code::REBALANCE_IN_PROGRESS
                if self
                    .groups
                    .get(&name)
                    .is_some_and(|group| !group.assignments.is_empty()) =>
            {
                code::REBALANCE_IN_PROGRESS
            }
            code::REBALANCE_IN_PROGRESS => code::REBALANCE_IN_PROGRESS,
            other => other,
        };
        let mut w = Writer::new();
        let topics = r.count().unwrap();
        w.count(topics);
        for _ in 0..topics {
            let topic = r.string().unwrap();
            w.string(&topic);
            let partitions = r.count().unwrap();
            w.count(partitions);
            for _ in 0..partitions {
                let partition = r.i32().unwrap();
                let offset = r.i64().unwrap();
                let _metadata = r.nullable_string().unwrap();
                if error == code::NONE {
                    self.groups
                        .get_mut(&name)
                        .unwrap()
                        .committed
                        .insert((topic.clone(), partition), offset);
                }
                w.i32(partition).i16(error);
            }
        }
        w.bytes
    }

    fn offset_fetch(&self, body: &[u8]) -> Vec<u8> {
        let mut r = Reader::new(body);
        let name = r.string().unwrap();
        let mut w = Writer::new();
        let topics = r.count().unwrap();
        w.count(topics);
        for _ in 0..topics {
            let topic = r.string().unwrap();
            w.string(&topic);
            let partitions = r.count().unwrap();
            w.count(partitions);
            for _ in 0..partitions {
                let partition = r.i32().unwrap();
                let offset = self
                    .groups
                    .get(&name)
                    .and_then(|group| group.committed.get(&(topic.clone(), partition)))
                    .copied()
                    .unwrap_or(-1);
                w.i32(partition)
                    .i64(offset)
                    .nullable_string(Some(""))
                    .i16(code::NONE);
            }
        }
        w.bytes
    }
}

pub use tcp::{RealKafka, TcpDouble, real};

mod tcp {
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::time::Duration;

    use super::{Double, KAFKA_URL_VARIABLE, Session};

    /// The double on a port of this machine, stopped when dropped.
    #[derive(Debug)]
    pub struct TcpDouble {
        port: u16,
        state: Arc<Mutex<Double>>,
        stopped: Arc<AtomicBool>,
    }

    impl TcpDouble {
        /// `double` listening on `127.0.0.1`, on a port the system picks,
        /// saying its broker is there.
        pub fn start(mut double: Double) -> TcpDouble {
            let listener = TcpListener::bind("127.0.0.1:0").expect("a port for the Kafka double");
            let port = listener.local_addr().expect("its port").port();
            double.host = "127.0.0.1".into();
            double.port = port;
            let state = Arc::new(Mutex::new(double));
            let stopped = Arc::new(AtomicBool::new(false));
            let (served, stop) = (Arc::clone(&state), Arc::clone(&stopped));
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        return;
                    }
                    let Ok(stream) = stream else {
                        continue;
                    };
                    let (served, stop) = (Arc::clone(&served), Arc::clone(&stop));
                    std::thread::spawn(move || serve(stream, &served, &stop));
                }
            });
            TcpDouble {
                port,
                state,
                stopped,
            }
        }

        pub fn port(&self) -> u16 {
            self.port
        }

        /// Its broker, as `brokers:` names it.
        pub fn brokers(&self) -> String {
            format!("127.0.0.1:{}", self.port)
        }

        /// Changes what it holds.
        pub fn with<T>(&self, change: impl FnOnce(&mut Double) -> T) -> T {
            change(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner))
        }

        /// What it holds and has been sent.
        pub fn state(&self) -> Double {
            self.with(|double| double.clone())
        }
    }

    impl Drop for TcpDouble {
        fn drop(&mut self) {
            self.stopped.store(true, Ordering::SeqCst);
            let _ = TcpStream::connect(("127.0.0.1", self.port));
        }
    }

    fn serve(mut stream: TcpStream, state: &Mutex<Double>, stopped: &AtomicBool) {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
        let mut session = Session::default();
        let mut input = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            if stopped.load(Ordering::SeqCst) {
                let _ = stream.shutdown(Shutdown::Both);
                return;
            }
            match stream.read(&mut buffer) {
                Ok(0) => return,
                Ok(read) => input.extend_from_slice(&buffer[..read]),
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                Err(_) => return,
            }
            for request in Double::frames(&mut input) {
                let answer = state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .answer(&mut session, &request);
                match answer {
                    Some(answer) => {
                        if stream.write_all(&answer).is_err() {
                            return;
                        }
                    }
                    None => {
                        let _ = stream.shutdown(Shutdown::Both);
                        return;
                    }
                }
            }
        }
    }

    /// A real broker for a test.
    #[derive(Clone, Debug)]
    pub struct RealKafka {
        /// Its bootstrap broker, `host:port`.
        pub brokers: String,
    }

    impl RealKafka {
        /// Creates a topic of `partitions` partitions named for this run
        /// and `what`, through CreateTopics (version 2), and gives its
        /// name: the driver itself never creates a topic.
        pub fn topic(&self, what: &str, partitions: i32) -> String {
            use crate::kafka::wire::{Reader, Writer};
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_nanos());
            let name = format!("jadpo-{what}-{}-{nanos}", std::process::id());
            let mut body = Writer::new();
            body.count(1)
                .string(&name)
                .i32(partitions)
                .i16(1)
                .count(0)
                .count(0)
                .i32(10_000)
                .bool(false);
            let mut header = Writer::new();
            header
                .i16(19)
                .i16(2)
                .i32(1)
                .nullable_string(Some("jadpo-test"));
            let mut request = Writer::new();
            request.i32((header.bytes.len() + body.bytes.len()) as i32);
            request.bytes.extend(header.bytes);
            request.bytes.extend(body.bytes);
            let mut stream = TcpStream::connect(self.brokers.split(',').next().unwrap())
                .expect("the real broker");
            stream
                .set_read_timeout(Some(Duration::from_secs(15)))
                .unwrap();
            stream.write_all(&request.bytes).unwrap();
            let mut size = [0u8; 4];
            stream.read_exact(&mut size).unwrap();
            let mut answer = vec![0u8; i32::from_be_bytes(size) as usize];
            stream.read_exact(&mut answer).unwrap();
            let mut r = Reader::new(&answer);
            let _correlation = r.i32().unwrap();
            let _throttle = r.i32().unwrap();
            for _ in 0..r.count().unwrap() {
                let _name = r.string().unwrap();
                let error = r.i16().unwrap();
                let _message = r.nullable_string().unwrap();
                // 36: the topic is there already.
                assert!(
                    error == 0 || error == 36,
                    "CreateTopics refused with {error}"
                );
            }
            name
        }
    }

    /// The real broker [`KAFKA_URL_VARIABLE`] names, `host:port` or
    /// `kafka://host:port`, reached over plain TCP with no credential;
    /// `None`, after a `skipped:` line, when the run names none.
    pub fn real() -> Option<RealKafka> {
        match std::env::var(KAFKA_URL_VARIABLE) {
            Ok(url) if !url.trim().is_empty() => {
                let brokers = url
                    .trim()
                    .trim_start_matches("kafka://")
                    .trim_end_matches('/')
                    .to_string();
                Some(RealKafka { brokers })
            }
            _ => {
                println!(
                    "skipped: no real Kafka broker: {KAFKA_URL_VARIABLE} is unset; the in-process double ran instead"
                );
                None
            }
        }
    }
}
