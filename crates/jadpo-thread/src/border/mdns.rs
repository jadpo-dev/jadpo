//! Multicast DNS (RFC 6762), as the devices of a Thread network are
//! published by it on the home's (chunk MT18): the messages, read and
//! written with the `domain` crate, which reads what those devices register
//! with too (`srp.rs`). What to say, and when, is `publish.rs`'s.
//!
//! A message is anyone's on the home's network: what is kept of one is its
//! first [`QUESTIONS`] questions and [`RECORDS`] records, and one that isn't
//! whole says nothing.

use std::net::Ipv6Addr;

use domain::base::iana::{Class, Rtype};
use domain::base::message_builder::{PushError, RecordSectionBuilder};
use domain::base::{
    Message, MessageBuilder, Name as Dns, ParsedName, ParsedRecord, StaticCompressor, ToName as _,
    Ttl,
};
use domain::rdata::dnssec::RtypeBitmap;
use domain::rdata::{Aaaa, Nsec, Ptr, Srv, Txt};

/// A name, the same in any case.
pub type Name = Dns<Vec<u8>>;

/// mDNS's port.
pub const PORT: u16 = 5353;

/// The longest message written: a whole packet's on any link with IPv6.
pub const MESSAGE_MAX: usize = 1280 - 48;

/// The longest message read (RFC 6762, section 17).
pub const HEARD_MAX: usize = 9000;

/// The most questions and records read of one message.
pub const QUESTIONS: usize = 128;
pub const RECORDS: usize = 512;

/// The top bit of a record's class: whoever hears it forgets the other
/// records of that name and kind (section 10.2). In a question it asks for
/// an answer to the asker alone (section 5.4).
const TOP: u16 = 0x8000;

/// What a record says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Data {
    /// PTR: a service of this type, or a type there are services of.
    Named(Name),
    /// SRV: where a service is.
    Place { port: u16, host: Name },
    /// TXT, a sequence of strings each after its length, one at least.
    Text(Vec<u8>),
    /// AAAA.
    Address(Ipv6Addr),
    /// NSEC: the name has records of these kinds alone (section 6.1).
    Only(Vec<Rtype>),
}

impl Data {
    pub fn kind(&self) -> Rtype {
        match self {
            Data::Named(_) => Rtype::PTR,
            Data::Place { .. } => Rtype::SRV,
            Data::Text(_) => Rtype::TXT,
            Data::Address(_) => Rtype::AAAA,
            Data::Only(_) => Rtype::NSEC,
        }
    }

    /// As a record holds it, its names written out whole.
    pub fn bytes(&self) -> Vec<u8> {
        match self {
            Data::Named(name) => name.as_slice().to_vec(),
            Data::Place { port, host } => {
                [&[0; 4], &port.to_be_bytes()[..], host.as_slice()].concat()
            }
            Data::Text(text) => text.clone(),
            Data::Address(address) => address.octets().to_vec(),
            // Never compared with another's.
            Data::Only(_) => Vec::new(),
        }
    }
}

/// A record to be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub owner: Name,
    pub data: Data,
}

/// A record that was heard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    pub owner: Name,
    pub kind: Rtype,
    pub ttl: u32,
    /// As [`Data::bytes`] has it.
    pub data: Vec<u8>,
}

/// What tells one record from every other: its owner, its kind, and what it
/// says, with its names in lower case, as a name is the same in any.
pub type Key = (Name, Rtype, Vec<u8>);

impl Heard {
    pub fn key(&self) -> Key {
        key(&self.owner, self.kind, self.data.clone())
    }
}

impl Record {
    pub fn key(&self) -> Key {
        key(&self.owner, self.data.kind(), self.data.bytes())
    }
}

fn key(owner: &Name, kind: Rtype, mut data: Vec<u8>) -> Key {
    let name = match kind {
        Rtype::PTR => data.get_mut(..),
        // After its numbers.
        Rtype::SRV => data.get_mut(6..),
        _ => None,
    };
    name.unwrap_or_default().make_ascii_lowercase();
    (owner.clone(), kind, data)
}

/// A question that was heard, of this class or any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub name: Name,
    pub kind: Rtype,
}

/// A message, as far as it is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Asks {
        id: u16,
        questions: Vec<Question>,
        /// What the asker knows already, of which there may be more in its
        /// next message (sections 7.1 and 7.2).
        known: Vec<Heard>,
        more: bool,
        /// What it is about to say, of names it asks whether anyone has
        /// (section 8.2).
        claims: Vec<Heard>,
    },
    Answers(Vec<Heard>),
}

/// Reads a message: `None` for one that isn't whole or isn't mDNS's.
pub fn read(message: &[u8]) -> Option<Said> {
    let message = Message::from_slice(message).ok()?;
    let header = message.header();
    // Of another kind, or an error, neither of which mDNS has (18.3, 18.11).
    if header.opcode().to_int() != 0 || header.rcode().to_int() != 0 {
        return None;
    }
    let (_, answers, authority, additional) = message.sections().ok()?;
    if header.qr() {
        let mut heard = Vec::new();
        keep(answers, &mut heard)?;
        keep(additional, &mut heard)?;
        return Some(Said::Answers(heard));
    }
    let mut questions: Vec<Question> = Vec::new();
    for question in message.question().take(QUESTIONS) {
        let question = question.ok()?;
        if !is_ours(question.qclass()) {
            continue;
        }
        let asked = Question {
            name: question.qname().to_vec(),
            kind: question.qtype(),
        };
        if !questions.contains(&asked) {
            questions.push(asked);
        }
    }
    let (mut known, mut claims) = (Vec::new(), Vec::new());
    keep(answers, &mut known)?;
    keep(authority, &mut claims)?;
    Some(Said::Asks {
        id: header.id(),
        questions,
        known,
        more: header.tc(),
        claims,
    })
}

fn is_ours(class: Class) -> bool {
    matches!(
        Class::from_int(class.to_int() & !TOP),
        Class::IN | Class::ANY
    )
}

/// Keeps the records of one section that there is room for.
fn keep<'a>(
    section: domain::base::message::RecordSection<'a, [u8]>,
    kept: &mut Vec<Heard>,
) -> Option<()> {
    for record in section {
        if kept.len() >= RECORDS {
            break;
        }
        let record = record.ok()?;
        if record.rtype() != Rtype::OPT
            && Class::from_int(record.class().to_int() & !TOP) == Class::IN
        {
            kept.push(Heard {
                owner: record.owner().to_vec(),
                kind: record.rtype(),
                ttl: record.ttl().as_secs(),
                data: data(&record)?,
            });
        }
    }
    Some(())
}

/// A record's data, the names in it that may be compressed written out.
fn data(record: &ParsedRecord<'_, [u8]>) -> Option<Vec<u8>> {
    type Within<'a> = ParsedName<&'a [u8]>;
    match record.rtype() {
        Rtype::PTR => {
            let read = record.to_record::<Ptr<Within<'_>>>().ok()??;
            Some(read.data().ptrdname().to_vec().as_slice().to_vec())
        }
        Rtype::SRV => {
            let read = record.to_record::<Srv<Within<'_>>>().ok()??;
            let read = read.data();
            let numbers = [read.priority(), read.weight(), read.port()];
            let mut data: Vec<u8> = numbers.into_iter().flat_map(u16::to_be_bytes).collect();
            data.extend(read.target().to_vec().as_slice());
            Some(data)
        }
        _ => {
            let read = record.to_record::<domain::base::UnknownRecordData<_>>();
            Some(read.ok()??.data().data().to_vec())
        }
    }
}

type Builder = MessageBuilder<StaticCompressor<Vec<u8>>>;

fn begun() -> Builder {
    let mut builder = MessageBuilder::from_target(StaticCompressor::new(Vec::new()))
        .unwrap_or_else(|never| match never {});
    builder.set_push_limit(MESSAGE_MAX);
    builder
}

/// Adds a record, or nothing where there is no room.
fn push(
    to: &mut impl RecordSectionBuilder<StaticCompressor<Vec<u8>>>,
    record: &Record,
    ttl: u32,
    flush: bool,
) -> Result<(), PushError> {
    // Records others may have of the same name are never one's to flush.
    let shared = matches!(record.data, Data::Named(_));
    let top = if flush && !shared { TOP } else { 0 };
    let class = Class::from_int(Class::IN.to_int() | top);
    let (owner, ttl) = (&record.owner, Ttl::from_secs(ttl));
    match &record.data {
        Data::Named(name) => to.push((owner, class, ttl, Ptr::new(name))),
        Data::Place { port, host } => to.push((owner, class, ttl, Srv::new(0, 0, *port, host))),
        Data::Text(text) => match Txt::from_octets(text.as_slice()) {
            Ok(text) => to.push((owner, class, ttl, text)),
            // None is kept that isn't strings.
            Err(_) => Err(PushError::ShortBuf),
        },
        Data::Address(address) => to.push((owner, class, ttl, Aaaa::new(*address))),
        Data::Only(kinds) => {
            let mut bitmap = RtypeBitmap::<Vec<u8>>::builder();
            for kind in kinds {
                bitmap.add(*kind).map_err(|_| PushError::ShortBuf)?;
            }
            to.push((owner, class, ttl, Nsec::new(owner, bitmap.finalize())))
        }
    }
}

/// Asks whether anyone has each of the names `claims`, saying what is about
/// to be said of it (section 8.1): `None` where there is no room for all.
///
/// The answers are asked for by multicast: this machine's other mDNS shares
/// the port, and would have what is sent to it alone (section 15.1).
pub fn probe(claims: &[(Name, Vec<Record>)], ttl: u32) -> Option<Vec<u8>> {
    let mut asked = begun().question();
    for (name, _) in claims {
        asked.push((name, Rtype::ANY)).ok()?;
    }
    let mut said = asked.authority();
    for record in claims.iter().flat_map(|(_, records)| records) {
        push(&mut said, record, ttl, false).ok()?;
    }
    Some(said.finish().into_target())
}

/// Asks for whatever there is of `names`, and how many of them there was
/// room for.
pub fn question<'a>(names: impl Iterator<Item = &'a Name>) -> (Vec<u8>, usize) {
    let mut asked = begun().question();
    let mut count = 0;
    for name in names {
        if asked.push((name, Rtype::ANY)).is_err() {
            break;
        }
        count += 1;
    }
    (asked.finish().into_target(), count)
}

/// Records said to everyone, each group whole or not at all, with how long
/// each lasts: those of `answers` there is room for, in their order, then
/// those of `beside`. How many groups of each it holds.
pub fn answer(
    answers: &[(&[Record], u32)],
    beside: &[(&[Record], u32)],
) -> (Vec<u8>, usize, usize) {
    written(begun().answer(), answers, beside, true)
}

/// Takes back `records`, as many as there is room for, and how many those
/// are: each by itself, so that what another says of the same name stays
/// (section 10.1). `None` where there is nothing to take back.
pub fn farewell(records: &[Record]) -> Option<(Vec<u8>, usize)> {
    let alone: Vec<(&[Record], u32)> = records.chunks(1).take(64).map(|one| (one, 0)).collect();
    let (message, count, _) = written(begun().answer(), &alone, &[], false);
    (count > 0).then_some((message, count))
}

/// What a resolver that isn't mDNS's asked, answered as DNS answers it
/// (section 6.7): with its question, and nothing flushed.
pub fn reply(
    id: u16,
    questions: &[Question],
    answers: &[(&[Record], u32)],
    beside: &[(&[Record], u32)],
) -> Option<Vec<u8>> {
    let mut builder = begun();
    builder.header_mut().set_id(id);
    let mut asked = builder.question();
    for question in questions {
        asked.push((&question.name, question.kind)).ok()?;
    }
    let (message, count, _) = written(asked.answer(), answers, beside, false);
    (count > 0).then_some(message)
}

fn written(
    mut said: domain::base::message_builder::AnswerBuilder<StaticCompressor<Vec<u8>>>,
    answers: &[(&[Record], u32)],
    beside: &[(&[Record], u32)],
    flush: bool,
) -> (Vec<u8>, usize, usize) {
    said.header_mut().set_qr(true);
    said.header_mut().set_aa(true);
    let mut count = 0;
    // Whole groups: a set flushed in part would lose the rest.
    for (group, ttl) in answers {
        let before = said.clone();
        if group
            .iter()
            .any(|record| push(&mut said, record, *ttl, flush).is_err())
        {
            said = before;
            break;
        }
        count += 1;
    }
    let mut more = said.additional();
    let mut added = 0;
    for (group, ttl) in beside {
        let before = more.clone();
        if group
            .iter()
            .any(|record| push(&mut more, record, *ttl, flush).is_err())
        {
            more = before;
            break;
        }
        added += 1;
    }
    (more.finish().into_target(), count, added)
}
