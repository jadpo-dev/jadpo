//! Kafka's protocol as the driver speaks it (chunk L2g): each request and
//! answer at one fixed version, every one of them a version Kafka 2.1 and
//! later take, Kafka 4's among them, and none of the "flexible" versions
//! with tagged fields; record batches in Kafka's second format, the only
//! one with headers; and what the double reads and writes, the same
//! code from the broker's side.
//!
//! | API | Key | Version |
//! |---|---|---|
//! | Produce | 0 | 3 |
//! | Fetch | 1 | 4 |
//! | ListOffsets | 2 | 1 |
//! | Metadata | 3 | 4 |
//! | OffsetCommit | 8 | 2 |
//! | OffsetFetch | 9 | 1 |
//! | FindCoordinator | 10 | 1 |
//! | JoinGroup | 11 | 2 |
//! | Heartbeat | 12 | 1 |
//! | LeaveGroup | 13 | 1 |
//! | SyncGroup | 14 | 1 |
//! | SaslHandshake | 17 | 1 |
//! | SaslAuthenticate | 36 | 0 |

/// Each API the driver calls, with the one version it calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api {
    Produce,
    Fetch,
    ListOffsets,
    Metadata,
    OffsetCommit,
    OffsetFetch,
    FindCoordinator,
    JoinGroup,
    Heartbeat,
    LeaveGroup,
    SyncGroup,
    SaslHandshake,
    SaslAuthenticate,
}

impl Api {
    pub fn key(self) -> i16 {
        match self {
            Api::Produce => 0,
            Api::Fetch => 1,
            Api::ListOffsets => 2,
            Api::Metadata => 3,
            Api::OffsetCommit => 8,
            Api::OffsetFetch => 9,
            Api::FindCoordinator => 10,
            Api::JoinGroup => 11,
            Api::Heartbeat => 12,
            Api::LeaveGroup => 13,
            Api::SyncGroup => 14,
            Api::SaslHandshake => 17,
            Api::SaslAuthenticate => 36,
        }
    }

    pub fn version(self) -> i16 {
        match self {
            Api::Produce => 3,
            Api::Fetch => 4,
            Api::ListOffsets | Api::OffsetFetch | Api::FindCoordinator => 1,
            Api::Metadata => 4,
            Api::OffsetCommit | Api::JoinGroup => 2,
            Api::Heartbeat | Api::LeaveGroup | Api::SyncGroup | Api::SaslHandshake => 1,
            Api::SaslAuthenticate => 0,
        }
    }

    pub fn from_key(key: i16) -> Option<Api> {
        [
            Api::Produce,
            Api::Fetch,
            Api::ListOffsets,
            Api::Metadata,
            Api::OffsetCommit,
            Api::OffsetFetch,
            Api::FindCoordinator,
            Api::JoinGroup,
            Api::Heartbeat,
            Api::LeaveGroup,
            Api::SyncGroup,
            Api::SaslHandshake,
            Api::SaslAuthenticate,
        ]
        .into_iter()
        .find(|api| api.key() == key)
    }
}

/// The client id every request carries.
pub const CLIENT_ID: &str = "jadpo";

/// Kafka's error codes the driver tells apart.
pub mod code {
    pub const NONE: i16 = 0;
    pub const OFFSET_OUT_OF_RANGE: i16 = 1;
    pub const CORRUPT_MESSAGE: i16 = 2;
    pub const UNKNOWN_TOPIC_OR_PARTITION: i16 = 3;
    pub const LEADER_NOT_AVAILABLE: i16 = 5;
    pub const NOT_LEADER_OR_FOLLOWER: i16 = 6;
    pub const REQUEST_TIMED_OUT: i16 = 7;
    pub const MESSAGE_TOO_LARGE: i16 = 10;
    pub const NETWORK_EXCEPTION: i16 = 13;
    pub const COORDINATOR_LOAD_IN_PROGRESS: i16 = 14;
    pub const COORDINATOR_NOT_AVAILABLE: i16 = 15;
    pub const NOT_COORDINATOR: i16 = 16;
    pub const RECORD_LIST_TOO_LARGE: i16 = 18;
    pub const NOT_ENOUGH_REPLICAS: i16 = 19;
    pub const NOT_ENOUGH_REPLICAS_AFTER_APPEND: i16 = 20;
    pub const ILLEGAL_GENERATION: i16 = 22;
    pub const INCONSISTENT_GROUP_PROTOCOL: i16 = 23;
    pub const INVALID_GROUP_ID: i16 = 24;
    pub const UNKNOWN_MEMBER_ID: i16 = 25;
    pub const INVALID_SESSION_TIMEOUT: i16 = 26;
    pub const REBALANCE_IN_PROGRESS: i16 = 27;
    pub const TOPIC_AUTHORIZATION_FAILED: i16 = 29;
    pub const GROUP_AUTHORIZATION_FAILED: i16 = 30;
    pub const CLUSTER_AUTHORIZATION_FAILED: i16 = 31;
    pub const UNSUPPORTED_SASL_MECHANISM: i16 = 33;
    pub const ILLEGAL_SASL_STATE: i16 = 34;
    pub const UNSUPPORTED_VERSION: i16 = 35;
    pub const KAFKA_STORAGE_ERROR: i16 = 56;
    pub const SASL_AUTHENTICATION_FAILED: i16 = 58;
    pub const INVALID_RECORD: i16 = 87;

    /// Whether a request refused with `code` may pass if sent again, as
    /// Kafka marks its own errors retriable.
    pub fn retriable(code: i16) -> bool {
        matches!(
            code,
            CORRUPT_MESSAGE
                | UNKNOWN_TOPIC_OR_PARTITION
                | LEADER_NOT_AVAILABLE
                | NOT_LEADER_OR_FOLLOWER
                | REQUEST_TIMED_OUT
                | NETWORK_EXCEPTION
                | COORDINATOR_LOAD_IN_PROGRESS
                | COORDINATOR_NOT_AVAILABLE
                | NOT_COORDINATOR
                | NOT_ENOUGH_REPLICAS
                | NOT_ENOUGH_REPLICAS_AFTER_APPEND
                | REBALANCE_IN_PROGRESS
                | KAFKA_STORAGE_ERROR
        ) || code == -1
    }

    /// Whether `code` says the connection's credential, its rights or
    /// its settings are wrong, which sending again won't mend.
    pub fn misconfigured(code: i16) -> bool {
        matches!(
            code,
            TOPIC_AUTHORIZATION_FAILED
                | GROUP_AUTHORIZATION_FAILED
                | CLUSTER_AUTHORIZATION_FAILED
                | UNSUPPORTED_SASL_MECHANISM
                | ILLEGAL_SASL_STATE
                | UNSUPPORTED_VERSION
                | SASL_AUTHENTICATION_FAILED
                | INVALID_GROUP_ID
                | INVALID_SESSION_TIMEOUT
                | INCONSISTENT_GROUP_PROTOCOL
        )
    }
}

/// What was sent couldn't be read as what it should be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unreadable(pub &'static str);

/// Writes Kafka's primitive types, big-endian.
#[derive(Debug, Default)]
pub struct Writer {
    pub bytes: Vec<u8>,
}

impl Writer {
    pub fn new() -> Writer {
        Writer::default()
    }

    pub fn i8(&mut self, value: i8) -> &mut Writer {
        self.bytes.extend_from_slice(&value.to_be_bytes());
        self
    }

    pub fn i16(&mut self, value: i16) -> &mut Writer {
        self.bytes.extend_from_slice(&value.to_be_bytes());
        self
    }

    pub fn i32(&mut self, value: i32) -> &mut Writer {
        self.bytes.extend_from_slice(&value.to_be_bytes());
        self
    }

    pub fn i64(&mut self, value: i64) -> &mut Writer {
        self.bytes.extend_from_slice(&value.to_be_bytes());
        self
    }

    pub fn bool(&mut self, value: bool) -> &mut Writer {
        self.bytes.push(u8::from(value));
        self
    }

    /// A length, which never passes `i32::MAX` for what the driver sends.
    fn len(&mut self, len: usize) -> &mut Writer {
        self.i32(i32::try_from(len).unwrap_or(i32::MAX))
    }

    pub fn string(&mut self, value: &str) -> &mut Writer {
        let len = i16::try_from(value.len()).unwrap_or(i16::MAX);
        self.i16(len);
        self.bytes.extend_from_slice(value.as_bytes());
        self
    }

    pub fn nullable_string(&mut self, value: Option<&str>) -> &mut Writer {
        match value {
            Some(value) => self.string(value),
            None => self.i16(-1),
        }
    }

    pub fn bytes(&mut self, value: &[u8]) -> &mut Writer {
        self.len(value.len());
        self.bytes.extend_from_slice(value);
        self
    }

    pub fn nullable_bytes(&mut self, value: Option<&[u8]>) -> &mut Writer {
        match value {
            Some(value) => self.bytes(value),
            None => self.i32(-1),
        }
    }

    /// An array's count; its items follow.
    pub fn count(&mut self, count: usize) -> &mut Writer {
        self.len(count)
    }

    /// A zigzag varint, as a record's fields are written.
    pub fn varint(&mut self, value: i64) -> &mut Writer {
        let mut zigzag = ((value << 1) ^ (value >> 63)) as u64;
        loop {
            let byte = (zigzag & 0x7f) as u8;
            zigzag >>= 7;
            if zigzag == 0 {
                self.bytes.push(byte);
                return self;
            }
            self.bytes.push(byte | 0x80);
        }
    }

    pub fn varbytes(&mut self, value: Option<&[u8]>) -> &mut Writer {
        match value {
            Some(value) => {
                self.varint(i64::try_from(value.len()).unwrap_or(i64::MAX));
                self.bytes.extend_from_slice(value);
                self
            }
            None => self.varint(-1),
        }
    }
}

/// Reads Kafka's primitive types from what was sent.
#[derive(Debug)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, at: 0 }
    }

    pub fn left(&self) -> usize {
        self.bytes.len().saturating_sub(self.at)
    }

    pub fn take(&mut self, len: usize) -> Result<&'a [u8], Unreadable> {
        let end = self
            .at
            .checked_add(len)
            .ok_or(Unreadable("a length past the end"))?;
        let taken = self
            .bytes
            .get(self.at..end)
            .ok_or(Unreadable("an answer cut short"))?;
        self.at = end;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Unreadable> {
        let taken = self.take(N)?;
        let mut out = [0u8; N];
        out.copy_from_slice(taken);
        Ok(out)
    }

    pub fn i8(&mut self) -> Result<i8, Unreadable> {
        Ok(i8::from_be_bytes(self.array()?))
    }

    pub fn i16(&mut self) -> Result<i16, Unreadable> {
        Ok(i16::from_be_bytes(self.array()?))
    }

    pub fn i32(&mut self) -> Result<i32, Unreadable> {
        Ok(i32::from_be_bytes(self.array()?))
    }

    pub fn u32(&mut self) -> Result<u32, Unreadable> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    pub fn i64(&mut self) -> Result<i64, Unreadable> {
        Ok(i64::from_be_bytes(self.array()?))
    }

    pub fn bool(&mut self) -> Result<bool, Unreadable> {
        Ok(self.i8()? != 0)
    }

    pub fn string(&mut self) -> Result<String, Unreadable> {
        self.nullable_string()?
            .ok_or(Unreadable("a null where a string must be"))
    }

    pub fn nullable_string(&mut self) -> Result<Option<String>, Unreadable> {
        let len = self.i16()?;
        if len < 0 {
            return Ok(None);
        }
        let taken = self.take(usize::try_from(len).unwrap_or(0))?;
        String::from_utf8(taken.to_vec())
            .map(Some)
            .map_err(|_| Unreadable("a string that isn't UTF-8"))
    }

    pub fn bytes(&mut self) -> Result<Vec<u8>, Unreadable> {
        Ok(self.nullable_bytes()?.unwrap_or_default())
    }

    pub fn nullable_bytes(&mut self) -> Result<Option<Vec<u8>>, Unreadable> {
        let len = self.i32()?;
        if len < 0 {
            return Ok(None);
        }
        Ok(Some(self.take(usize::try_from(len).unwrap_or(0))?.to_vec()))
    }

    /// An array's count: 0 for a null array.
    pub fn count(&mut self) -> Result<usize, Unreadable> {
        let count = self.i32()?;
        let count = usize::try_from(count).unwrap_or(0);
        // Each item is a byte at least: a count past what is left can't be.
        if count > self.left() {
            return Err(Unreadable("an array longer than the answer"));
        }
        Ok(count)
    }

    pub fn varint(&mut self) -> Result<i64, Unreadable> {
        let mut value: u64 = 0;
        for shift in (0..64).step_by(7) {
            let byte = self.array::<1>()?[0];
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                let signed = (value >> 1) as i64 ^ -((value & 1) as i64);
                return Ok(signed);
            }
        }
        Err(Unreadable("a varint longer than ten bytes"))
    }

    pub fn varbytes(&mut self) -> Result<Option<Vec<u8>>, Unreadable> {
        let len = self.varint()?;
        if len < 0 {
            return Ok(None);
        }
        let len = usize::try_from(len).map_err(|_| Unreadable("a length too long"))?;
        Ok(Some(self.take(len)?.to_vec()))
    }

    /// Whatever is left.
    pub fn rest(&mut self) -> &'a [u8] {
        let rest = self.bytes.get(self.at..).unwrap_or_default();
        self.at = self.bytes.len();
        rest
    }
}

/// A request as it is written on a connection: its size, its header
/// (API key, version, correlation id and [`CLIENT_ID`]) and `body`.
pub fn request(api: Api, correlation: i32, body: &[u8]) -> Vec<u8> {
    let mut header = Writer::new();
    header
        .i16(api.key())
        .i16(api.version())
        .i32(correlation)
        .nullable_string(Some(CLIENT_ID));
    let mut out = Writer::new();
    out.i32(i32::try_from(header.bytes.len() + body.len()).unwrap_or(i32::MAX));
    out.bytes.extend_from_slice(&header.bytes);
    out.bytes.extend_from_slice(body);
    out.bytes
}

// --- Bodies the driver writes and reads -------------------------------------

/// One partition's place in a topic, and its leader.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartitionMeta {
    pub error: i16,
    pub partition: i32,
    pub leader: i32,
}

/// What Metadata says of the brokers and of one topic.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Metadata {
    /// Each broker by its node id: its host and port.
    pub brokers: Vec<(i32, String, u16)>,
    /// The topic's error, and its partitions in order.
    pub topic_error: i16,
    pub partitions: Vec<PartitionMeta>,
}

pub fn metadata_request(topic: &str) -> Vec<u8> {
    let mut out = Writer::new();
    out.count(1).string(topic).bool(false);
    out.bytes
}

pub fn read_metadata(body: &[u8], topic: &str) -> Result<Metadata, Unreadable> {
    let mut r = Reader::new(body);
    let _throttle = r.i32()?;
    let mut out = Metadata::default();
    for _ in 0..r.count()? {
        let node = r.i32()?;
        let host = r.string()?;
        let port = r.i32()?;
        let _rack = r.nullable_string()?;
        out.brokers
            .push((node, host, u16::try_from(port).unwrap_or(0)));
    }
    let _cluster = r.nullable_string()?;
    let _controller = r.i32()?;
    let mut found = false;
    for _ in 0..r.count()? {
        let error = r.i16()?;
        let name = r.string()?;
        let _internal = r.bool()?;
        let mut partitions = Vec::new();
        for _ in 0..r.count()? {
            let error = r.i16()?;
            let partition = r.i32()?;
            let leader = r.i32()?;
            for _ in 0..r.count()? {
                r.i32()?;
            }
            for _ in 0..r.count()? {
                r.i32()?;
            }
            partitions.push(PartitionMeta {
                error,
                partition,
                leader,
            });
        }
        if name == topic {
            found = true;
            out.topic_error = error;
            partitions.sort_by_key(|meta| meta.partition);
            out.partitions = partitions;
        }
    }
    if !found {
        out.topic_error = code::UNKNOWN_TOPIC_OR_PARTITION;
    }
    Ok(out)
}

/// Produce: one batch to one partition, every replica in sync
/// acknowledging it (`acks` -1), within `timeout_ms`.
pub fn produce_request(topic: &str, partition: i32, batch: &[u8], timeout_ms: i32) -> Vec<u8> {
    let mut out = Writer::new();
    out.nullable_string(None)
        .i16(-1)
        .i32(timeout_ms)
        .count(1)
        .string(topic)
        .count(1)
        .i32(partition)
        .nullable_bytes(Some(batch));
    out.bytes
}

/// Produce's answer for the one partition: its error code.
pub fn read_produce(body: &[u8]) -> Result<i16, Unreadable> {
    let mut r = Reader::new(body);
    let mut error = None;
    for _ in 0..r.count()? {
        let _name = r.string()?;
        for _ in 0..r.count()? {
            let _partition = r.i32()?;
            let code = r.i16()?;
            let _base = r.i64()?;
            let _time = r.i64()?;
            error.get_or_insert(code);
        }
    }
    error.ok_or(Unreadable("a produce answer naming no partition"))
}

/// Fetch: from each `(partition, offset)` of `topic`, at most
/// `partition_max` bytes, waiting `max_wait_ms` for any, only what
/// transactions committed.
pub fn fetch_request(
    topic: &str,
    positions: &[(i32, i64)],
    max_wait_ms: i32,
    partition_max: i32,
) -> Vec<u8> {
    let mut out = Writer::new();
    out.i32(-1)
        .i32(max_wait_ms)
        .i32(1)
        .i32(partition_max.saturating_mul(i32::try_from(positions.len()).unwrap_or(1)))
        .i8(1)
        .count(1)
        .string(topic)
        .count(positions.len());
    for (partition, offset) in positions {
        out.i32(*partition).i64(*offset).i32(partition_max);
    }
    out.bytes
}

/// One partition's part of a Fetch answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    pub partition: i32,
    pub error: i16,
    /// Each aborted transaction: its producer and its first offset.
    pub aborted: Vec<(i64, i64)>,
    pub records: Vec<u8>,
}

pub fn read_fetch(body: &[u8]) -> Result<Vec<Fetched>, Unreadable> {
    let mut r = Reader::new(body);
    let _throttle = r.i32()?;
    let mut out = Vec::new();
    for _ in 0..r.count()? {
        let _topic = r.string()?;
        for _ in 0..r.count()? {
            let partition = r.i32()?;
            let error = r.i16()?;
            let _high = r.i64()?;
            let _stable = r.i64()?;
            let mut aborted = Vec::new();
            let count = r.i32()?;
            for _ in 0..count.max(0) {
                let producer = r.i64()?;
                let first = r.i64()?;
                aborted.push((producer, first));
            }
            let records = r.nullable_bytes()?.unwrap_or_default();
            out.push(Fetched {
                partition,
                error,
                aborted,
                records,
            });
        }
    }
    Ok(out)
}

/// The earliest offset Kafka still keeps: what ListOffsets is asked for.
pub const EARLIEST: i64 = -2;

pub fn list_offsets_request(topic: &str, partitions: &[i32]) -> Vec<u8> {
    let mut out = Writer::new();
    out.i32(-1).count(1).string(topic).count(partitions.len());
    for partition in partitions {
        out.i32(*partition).i64(EARLIEST);
    }
    out.bytes
}

/// Each partition's earliest offset, or its error.
pub fn read_list_offsets(body: &[u8]) -> Result<Vec<(i32, i16, i64)>, Unreadable> {
    let mut r = Reader::new(body);
    let mut out = Vec::new();
    for _ in 0..r.count()? {
        let _topic = r.string()?;
        for _ in 0..r.count()? {
            let partition = r.i32()?;
            let error = r.i16()?;
            let _time = r.i64()?;
            let offset = r.i64()?;
            out.push((partition, error, offset));
        }
    }
    Ok(out)
}

/// The group's coordinator: its error, node, host and port.
pub fn find_coordinator_request(group: &str) -> Vec<u8> {
    let mut out = Writer::new();
    out.string(group).i8(0);
    out.bytes
}

pub fn read_find_coordinator(body: &[u8]) -> Result<(i16, String, u16), Unreadable> {
    let mut r = Reader::new(body);
    let _throttle = r.i32()?;
    let error = r.i16()?;
    let _message = r.nullable_string()?;
    let _node = r.i32()?;
    let host = r.string()?;
    let port = r.i32()?;
    Ok((error, host, u16::try_from(port).unwrap_or(0)))
}

/// The consumer protocol's type, and the one assignor the driver offers:
/// Kafka's own `range`, so a broker's tools describe the group.
pub const PROTOCOL_TYPE: &str = "consumer";
pub const ASSIGNOR: &str = "range";

/// A member's subscription, the consumer protocol's version 0.
pub fn subscription(topic: &str) -> Vec<u8> {
    let mut out = Writer::new();
    out.i16(0).count(1).string(topic).nullable_bytes(None);
    out.bytes
}

pub fn read_subscription(bytes: &[u8]) -> Result<Vec<String>, Unreadable> {
    let mut r = Reader::new(bytes);
    let _version = r.i16()?;
    let mut out = Vec::new();
    for _ in 0..r.count()? {
        out.push(r.string()?);
    }
    Ok(out)
}

/// A member's assignment, the consumer protocol's version 0.
pub fn assignment(topic: &str, partitions: &[i32]) -> Vec<u8> {
    let mut out = Writer::new();
    out.i16(0).count(1).string(topic).count(partitions.len());
    for partition in partitions {
        out.i32(*partition);
    }
    out.nullable_bytes(None);
    out.bytes
}

/// The partitions of `topic` an assignment hands its member.
pub fn read_assignment(bytes: &[u8], topic: &str) -> Result<Vec<i32>, Unreadable> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let mut r = Reader::new(bytes);
    let _version = r.i16()?;
    let mut out = Vec::new();
    for _ in 0..r.count()? {
        let name = r.string()?;
        for _ in 0..r.count()? {
            let partition = r.i32()?;
            if name == topic {
                out.push(partition);
            }
        }
    }
    out.sort_unstable();
    Ok(out)
}

pub fn join_group_request(
    group: &str,
    session_ms: i32,
    rebalance_ms: i32,
    member: &str,
    topic: &str,
) -> Vec<u8> {
    let mut out = Writer::new();
    out.string(group)
        .i32(session_ms)
        .i32(rebalance_ms)
        .string(member)
        .string(PROTOCOL_TYPE)
        .count(1)
        .string(ASSIGNOR)
        .bytes(&subscription(topic));
    out.bytes
}

/// JoinGroup's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Joined {
    pub error: i16,
    pub generation: i32,
    pub leader: String,
    pub member: String,
    /// Every member and its subscription, given only to the leader.
    pub members: Vec<(String, Vec<u8>)>,
}

pub fn read_join_group(body: &[u8]) -> Result<Joined, Unreadable> {
    let mut r = Reader::new(body);
    let _throttle = r.i32()?;
    let error = r.i16()?;
    let generation = r.i32()?;
    let _protocol = r.string()?;
    let leader = r.string()?;
    let member = r.string()?;
    let mut members = Vec::new();
    for _ in 0..r.count()? {
        let id = r.string()?;
        let metadata = r.bytes()?;
        members.push((id, metadata));
    }
    Ok(Joined {
        error,
        generation,
        leader,
        member,
        members,
    })
}

pub fn sync_group_request(
    group: &str,
    generation: i32,
    member: &str,
    assignments: &[(String, Vec<u8>)],
) -> Vec<u8> {
    let mut out = Writer::new();
    out.string(group)
        .i32(generation)
        .string(member)
        .count(assignments.len());
    for (member, assignment) in assignments {
        out.string(member).bytes(assignment);
    }
    out.bytes
}

/// SyncGroup's answer: its error and this member's assignment.
pub fn read_sync_group(body: &[u8]) -> Result<(i16, Vec<u8>), Unreadable> {
    let mut r = Reader::new(body);
    let _throttle = r.i32()?;
    let error = r.i16()?;
    let assignment = r.bytes()?;
    Ok((error, assignment))
}

pub fn heartbeat_request(group: &str, generation: i32, member: &str) -> Vec<u8> {
    let mut out = Writer::new();
    out.string(group).i32(generation).string(member);
    out.bytes
}

pub fn leave_group_request(group: &str, member: &str) -> Vec<u8> {
    let mut out = Writer::new();
    out.string(group).string(member);
    out.bytes
}

/// Heartbeat's and LeaveGroup's answer: their error.
pub fn read_throttled_error(body: &[u8]) -> Result<i16, Unreadable> {
    let mut r = Reader::new(body);
    let _throttle = r.i32()?;
    r.i16()
}

/// OffsetCommit: each `(partition, offset)` of `topic` for the group's
/// member in `generation`, kept as long as the broker keeps offsets.
pub fn offset_commit_request(
    group: &str,
    generation: i32,
    member: &str,
    topic: &str,
    offsets: &[(i32, i64)],
) -> Vec<u8> {
    let mut out = Writer::new();
    out.string(group)
        .i32(generation)
        .string(member)
        .i64(-1)
        .count(1)
        .string(topic)
        .count(offsets.len());
    for (partition, offset) in offsets {
        out.i32(*partition).i64(*offset).nullable_string(None);
    }
    out.bytes
}

/// OffsetCommit's answer: the first error any partition gave, or none.
pub fn read_offset_commit(body: &[u8]) -> Result<i16, Unreadable> {
    let mut r = Reader::new(body);
    let mut first = code::NONE;
    for _ in 0..r.count()? {
        let _topic = r.string()?;
        for _ in 0..r.count()? {
            let _partition = r.i32()?;
            let error = r.i16()?;
            if first == code::NONE {
                first = error;
            }
        }
    }
    Ok(first)
}

pub fn offset_fetch_request(group: &str, topic: &str, partitions: &[i32]) -> Vec<u8> {
    let mut out = Writer::new();
    out.string(group)
        .count(1)
        .string(topic)
        .count(partitions.len());
    for partition in partitions {
        out.i32(*partition);
    }
    out.bytes
}

/// Each partition's committed offset (-1 for none), and its error.
pub fn read_offset_fetch(body: &[u8]) -> Result<Vec<(i32, i64, i16)>, Unreadable> {
    let mut r = Reader::new(body);
    let mut out = Vec::new();
    for _ in 0..r.count()? {
        let _topic = r.string()?;
        for _ in 0..r.count()? {
            let partition = r.i32()?;
            let offset = r.i64()?;
            let _metadata = r.nullable_string()?;
            let error = r.i16()?;
            out.push((partition, offset, error));
        }
    }
    Ok(out)
}

pub fn sasl_handshake_request(mechanism: &str) -> Vec<u8> {
    let mut out = Writer::new();
    out.string(mechanism);
    out.bytes
}

/// SaslHandshake's answer: its error and the mechanisms the broker takes.
pub fn read_sasl_handshake(body: &[u8]) -> Result<(i16, Vec<String>), Unreadable> {
    let mut r = Reader::new(body);
    let error = r.i16()?;
    let mut mechanisms = Vec::new();
    for _ in 0..r.count()? {
        mechanisms.push(r.string()?);
    }
    Ok((error, mechanisms))
}

pub fn sasl_authenticate_request(bytes: &[u8]) -> Vec<u8> {
    let mut out = Writer::new();
    out.bytes(bytes);
    out.bytes
}

/// SaslAuthenticate's answer: its error and the server's bytes. The
/// broker's message is never kept, since it can echo what was sent.
pub fn read_sasl_authenticate(body: &[u8]) -> Result<(i16, Vec<u8>), Unreadable> {
    let mut r = Reader::new(body);
    let error = r.i16()?;
    let _message = r.nullable_string()?;
    let bytes = r.bytes()?;
    Ok((error, bytes))
}

// --- Record batches -----------------------------------------------------------

/// How a batch's records are compressed, from its attributes' low bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compression {
    None,
    Gzip,
    Snappy,
    Lz4,
    Zstd,
}

impl Compression {
    pub fn bits(self) -> i16 {
        match self {
            Compression::None => 0,
            Compression::Gzip => 1,
            Compression::Snappy => 2,
            Compression::Lz4 => 3,
            Compression::Zstd => 4,
        }
    }

    pub fn from_bits(bits: i16) -> Option<Compression> {
        match bits & 0x07 {
            0 => Some(Compression::None),
            1 => Some(Compression::Gzip),
            2 => Some(Compression::Snappy),
            3 => Some(Compression::Lz4),
            4 => Some(Compression::Zstd),
            _ => None,
        }
    }
}

/// One record to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub key: Option<Vec<u8>>,
    pub value: Option<Vec<u8>>,
    pub headers: Vec<(String, Vec<u8>)>,
}

/// One record read back, with its offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadRecord {
    pub offset: i64,
    pub key: Option<Vec<u8>>,
    pub value: Option<Vec<u8>>,
    pub headers: Vec<(String, Vec<u8>)>,
}

/// What a batch's header says, beside its records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchHeader {
    pub base_offset: i64,
    pub last_offset: i64,
    pub producer_id: i64,
    pub transactional: bool,
    pub control: bool,
}

const TRANSACTIONAL: i16 = 0x10;
const CONTROL: i16 = 0x20;

/// The records of one batch written at `timestamp` in Kafka's second
/// format, numbered from 0 (the broker gives the offsets), compressed as
/// `compression` says, with no producer id (not idempotent: the event's
/// id is what a receiver drops a repeat by), or `producer` as the
/// double's transactions give.
pub fn batch(
    records: &[Record],
    timestamp: i64,
    compression: Compression,
    producer: Option<(i64, bool, bool)>,
) -> Vec<u8> {
    let mut body = Writer::new();
    for (at, record) in records.iter().enumerate() {
        let mut one = Writer::new();
        one.i8(0)
            .varint(0)
            .varint(i64::try_from(at).unwrap_or(0))
            .varbytes(record.key.as_deref())
            .varbytes(record.value.as_deref())
            .varint(i64::try_from(record.headers.len()).unwrap_or(0));
        for (name, value) in &record.headers {
            one.varbytes(Some(name.as_bytes())).varbytes(Some(value));
        }
        body.varint(i64::try_from(one.bytes.len()).unwrap_or(0));
        body.bytes.extend_from_slice(&one.bytes);
    }
    let packed = super::codec::compress(compression, &body.bytes);
    let (producer_id, transactional, control) = producer.unwrap_or((-1, false, false));
    let mut attributes = compression.bits();
    if transactional {
        attributes |= TRANSACTIONAL;
    }
    if control {
        attributes |= CONTROL;
    }
    let last = i32::try_from(records.len().saturating_sub(1)).unwrap_or(0);
    // From the attributes to the end: what the CRC covers.
    let mut tail = Writer::new();
    tail.i16(attributes)
        .i32(last)
        .i64(timestamp)
        .i64(timestamp)
        .i64(producer_id)
        .i16(if producer_id < 0 { -1 } else { 0 })
        .i32(-1)
        .count(records.len());
    tail.bytes.extend_from_slice(&packed);
    let crc = crc32c(&tail.bytes);
    let mut out = Writer::new();
    out.i64(0)
        // The length counts from the leader epoch on.
        .i32(i32::try_from(4 + 1 + 4 + tail.bytes.len()).unwrap_or(i32::MAX))
        .i32(-1)
        .i8(2)
        .i32(crc as i32);
    out.bytes.extend_from_slice(&tail.bytes);
    out.bytes
}

/// Sets a batch's base offset, as a broker does when it appends it.
pub fn set_base_offset(batch: &mut [u8], base: i64) {
    if let Some(head) = batch.get_mut(..8) {
        head.copy_from_slice(&base.to_be_bytes());
    }
}

/// Each batch in `records`, a Fetch answer's, with its records: a batch
/// cut short at the end, which a broker sends when it reaches its size
/// limit, is left for the next fetch.
pub fn read_batches(records: &[u8]) -> Result<Vec<(BatchHeader, Vec<ReadRecord>)>, Unreadable> {
    let mut out = Vec::new();
    let mut r = Reader::new(records);
    while r.left() >= 12 {
        let base_offset = r.i64()?;
        let length = r.i32()?;
        let Ok(length) = usize::try_from(length) else {
            return Err(Unreadable("a batch of negative length"));
        };
        if length > r.left() {
            break;
        }
        let whole = r.take(length)?;
        let mut b = Reader::new(whole);
        let _epoch = b.i32()?;
        let magic = b.i8()?;
        if magic != 2 {
            return Err(Unreadable(
                "a batch in Kafka's first formats, which the driver doesn't read",
            ));
        }
        let crc = b.u32()?;
        let checked = b.rest();
        if crc32c(checked) != crc {
            return Err(Unreadable("a batch whose CRC doesn't match"));
        }
        let mut b = Reader::new(checked);
        let attributes = b.i16()?;
        let last_delta = b.i32()?;
        let _first_time = b.i64()?;
        let _max_time = b.i64()?;
        let producer_id = b.i64()?;
        let _producer_epoch = b.i16()?;
        let _sequence = b.i32()?;
        let count = b.i32()?;
        let compression = Compression::from_bits(attributes)
            .ok_or(Unreadable("a batch compressed in no codec Kafka names"))?;
        let packed = b.rest();
        let body = super::codec::decompress(compression, packed)?;
        let mut rr = Reader::new(&body);
        let mut read = Vec::new();
        for _ in 0..count.max(0) {
            let len = rr.varint()?;
            let len = usize::try_from(len).map_err(|_| Unreadable("a record's length"))?;
            let one = rr.take(len)?;
            let mut o = Reader::new(one);
            let _attributes = o.i8()?;
            let _time = o.varint()?;
            let delta = o.varint()?;
            let key = o.varbytes()?;
            let value = o.varbytes()?;
            let mut headers = Vec::new();
            for _ in 0..o.varint()?.max(0) {
                let name = o.varbytes()?.unwrap_or_default();
                let value = o.varbytes()?.unwrap_or_default();
                headers.push((String::from_utf8_lossy(&name).into_owned(), value));
            }
            read.push(ReadRecord {
                offset: base_offset.saturating_add(delta),
                key,
                value,
                headers,
            });
        }
        out.push((
            BatchHeader {
                base_offset,
                last_offset: base_offset.saturating_add(i64::from(last_delta)),
                producer_id,
                transactional: attributes & TRANSACTIONAL != 0,
                control: attributes & CONTROL != 0,
            },
            read,
        ));
    }
    Ok(out)
}

/// The records of `batches` a consumer reading committed transactions
/// takes, at or after `from`: none of a control batch, and none of a
/// transaction that `aborted` (each its producer and first offset) names,
/// from its first offset until its producer's abort marker.
pub fn committed(
    batches: Vec<(BatchHeader, Vec<ReadRecord>)>,
    aborted: &[(i64, i64)],
    from: i64,
) -> Vec<ReadRecord> {
    let mut pending: Vec<(i64, i64)> = aborted.to_vec();
    pending.sort_by_key(|(_, first)| *first);
    let mut pending = pending.into_iter().peekable();
    let mut aborting: std::collections::BTreeSet<i64> = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for (header, records) in batches {
        while let Some((producer, _)) = pending.next_if(|(_, first)| *first <= header.last_offset) {
            aborting.insert(producer);
        }
        if header.control {
            // An abort marker ends its producer's aborted transaction.
            if records.iter().any(|record| {
                record
                    .key
                    .as_deref()
                    .and_then(|key| key.get(2..4))
                    .is_some_and(|kind| kind == [0, 0])
            }) {
                aborting.remove(&header.producer_id);
            }
            continue;
        }
        if header.transactional && aborting.contains(&header.producer_id) {
            continue;
        }
        out.extend(records.into_iter().filter(|record| record.offset >= from));
    }
    out
}

/// CRC-32C (Castagnoli), what a batch's CRC is.
pub fn crc32c(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0u32; 256];
        let mut n = 0;
        while n < 256 {
            let mut c = n as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 {
                    0x82F6_3B78 ^ (c >> 1)
                } else {
                    c >> 1
                };
                k += 1;
            }
            table[n] = c;
            n += 1;
        }
        table
    };
    let mut crc = !0u32;
    for byte in bytes {
        let index = ((crc ^ u32::from(*byte)) & 0xff) as usize;
        crc = TABLE.get(index).copied().unwrap_or(0) ^ (crc >> 8);
    }
    !crc
}

/// Kafka's own murmur2 hash, which its default partitioner places a keyed
/// record with, so a key goes where a Java producer would put it.
pub fn murmur2(data: &[u8]) -> i32 {
    const SEED: u32 = 0x9747_b28c;
    const M: u32 = 0x5bd1_e995;
    const R: u32 = 24;
    let len = data.len();
    let mut h: u32 = SEED ^ (len as u32);
    let mut chunks = data.chunks_exact(4);
    for chunk in &mut chunks {
        let mut k = u32::from_le_bytes([
            chunk.first().copied().unwrap_or(0),
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
            chunk.get(3).copied().unwrap_or(0),
        ]);
        k = k.wrapping_mul(M);
        k ^= k >> R;
        k = k.wrapping_mul(M);
        h = h.wrapping_mul(M);
        h ^= k;
    }
    let tail = chunks.remainder();
    if tail.len() >= 3 {
        h ^= u32::from(tail.get(2).copied().unwrap_or(0)) << 16;
    }
    if tail.len() >= 2 {
        h ^= u32::from(tail.get(1).copied().unwrap_or(0)) << 8;
    }
    if !tail.is_empty() {
        h ^= u32::from(tail.first().copied().unwrap_or(0));
        h = h.wrapping_mul(M);
    }
    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^= h >> 15;
    h as i32
}

/// The partition of `count` a record keyed `key` goes to, as Kafka's
/// default partitioner places it.
pub fn partition_of(key: &[u8], count: usize) -> usize {
    let positive = (murmur2(key) & 0x7fff_ffff) as usize;
    positive % count.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn murmur2_matches_kafkas_own_test_cases() {
        for (key, hash) in [
            ("21", -973_932_308),
            ("foobar", -790_332_482),
            ("a-little-bit-long-string", -985_981_536),
            ("a-little-bit-longer-string", -1_486_304_829),
            (
                "lkjh234lh9fiuh90y23oiuhsafujhadof229phr9h19h89h8",
                -58_897_971,
            ),
            ("abc", 479_470_107),
        ] {
            assert_eq!(murmur2(key.as_bytes()), hash, "{key}");
        }
    }

    #[test]
    fn crc32c_matches_its_check_value() {
        assert_eq!(crc32c(b"123456789"), 0xE306_9283);
    }

    #[test]
    fn varints_are_zigzag_and_read_back() {
        for value in [
            0,
            1,
            -1,
            63,
            -64,
            64,
            300,
            -300,
            i64::from(i32::MAX),
            i64::MIN,
        ] {
            let mut w = Writer::new();
            w.varint(value);
            assert_eq!(Reader::new(&w.bytes).varint(), Ok(value), "{value}");
        }
        let mut w = Writer::new();
        w.varint(-1);
        assert_eq!(w.bytes, [1]);
        let mut w = Writer::new();
        w.varint(150);
        assert_eq!(w.bytes, [0xac, 0x02]);
    }

    #[test]
    fn a_batch_reads_back_in_every_codec() {
        let records = vec![
            Record {
                key: Some(b"k-1".to_vec()),
                value: Some(br#"{"id":"1"}"#.to_vec()),
                headers: vec![("traceparent".into(), b"00-ab".to_vec())],
            },
            Record {
                key: None,
                value: None,
                headers: Vec::new(),
            },
        ];
        for compression in [
            Compression::None,
            Compression::Gzip,
            Compression::Snappy,
            Compression::Lz4,
            Compression::Zstd,
        ] {
            let mut written = batch(&records, 1_792_486_800_000, compression, None);
            set_base_offset(&mut written, 40);
            let read = read_batches(&written).expect("it reads");
            assert_eq!(read.len(), 1, "{compression:?}");
            let (header, got) = &read[0];
            assert_eq!((header.base_offset, header.last_offset), (40, 41));
            assert_eq!(got[0].offset, 40);
            assert_eq!(got[0].value.as_deref(), Some(&br#"{"id":"1"}"#[..]));
            assert_eq!(got[0].headers, records[0].headers);
            assert_eq!((got[1].offset, got[1].value.clone()), (41, None));
        }
    }

    #[test]
    fn a_batch_cut_short_is_left_and_a_bad_crc_refused() {
        let one = batch(
            &[Record {
                key: None,
                value: Some(b"x".to_vec()),
                headers: Vec::new(),
            }],
            0,
            Compression::None,
            None,
        );
        let mut two = one.clone();
        set_base_offset(&mut two, 1);
        let mut joined = one.clone();
        joined.extend_from_slice(&two[..two.len() - 3]);
        assert_eq!(read_batches(&joined).expect("reads").len(), 1);
        let mut broken = one;
        let end = broken.len() - 1;
        broken[end] ^= 0xff;
        assert!(read_batches(&broken).is_err());
    }

    #[test]
    fn records_of_an_aborted_transaction_and_control_batches_are_skipped() {
        let value = |text: &str| Record {
            key: None,
            value: Some(text.as_bytes().to_vec()),
            headers: Vec::new(),
        };
        let marker = |kind: i16| Record {
            key: Some([0i16.to_be_bytes(), kind.to_be_bytes()].concat()),
            value: Some(Vec::new()),
            headers: Vec::new(),
        };
        let mut all = Vec::new();
        for (base, records, producer) in [
            (0, vec![value("plain")], None),
            (1, vec![value("aborted")], Some((7, true, false))),
            (2, vec![value("kept")], Some((8, true, false))),
            (3, vec![marker(0)], Some((7, true, true))),
            (4, vec![marker(1)], Some((8, true, true))),
            (5, vec![value("after")], Some((7, true, false))),
        ] {
            let mut written = batch(&records, 0, Compression::None, producer);
            set_base_offset(&mut written, base);
            all.extend(written);
        }
        let batches = read_batches(&all).expect("reads");
        let taken: Vec<String> = committed(batches, &[(7, 1)], 0)
            .into_iter()
            .map(|record| String::from_utf8(record.value.unwrap()).unwrap())
            .collect();
        assert_eq!(taken, ["plain", "kept", "after"]);
    }
}
