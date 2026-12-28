//! A Thread network's service registration server (RFC 9665, chunk MT13):
//! a device on Jadpo's own network says here what it answers as and where,
//! as one on Wi-Fi says it over mDNS.
//!
//! A registration is one DNS Update, which holds a host's name, addresses
//! and services, its public key, how long it asks to be kept (its lease)
//! and its signature with that key, SIG(0). [`Registry::update`] reads one
//! and gives the answer to send back.
//!
//! Whoever holds the network's key can send one, so it is a stranger's:
//!
//! - **What it holds is bounded**: its length and records, the hosts kept,
//!   each one's services and addresses, and both leases.
//! - **A name is its first holder's.** The key a host first came with is
//!   kept until its key lease ends, and a name it holds is given to no
//!   other key, unless room is short: then names nothing is registered
//!   under go first, the oldest before the others. The signature is checked over exactly the bytes signed, and
//!   nothing changes before it is.
//! - **An address is on the network** or isn't kept. Whoever holds the key
//!   can say which those are too, so none is ever one of this machine's
//!   other networks (`Prefixes` in src/mesh.rs).
//! - **None of it is believed.** It only says where to look: a device
//!   proves who it is over Matter, with its operational certificate.
//!
//! As in OpenThread's own server, a signature's times aren't checked, since
//! a device may have no clock. So one that holds the network's key and
//! heard an update may send it again, and put back what it said.

use std::collections::HashMap;
use std::net::Ipv6Addr;
use std::time::{Duration, Instant};

use domain::base::iana::{Class, Opcode, Rcode, Rtype};
use domain::base::name::Label;
use domain::base::{Message, Name, ParsedName, ToName as _};
use domain::dep::octseq::Parser;
use domain::rdata::{Aaaa, Ptr, Srv};
use p256::ecdsa::signature::Verifier as _;
use p256::ecdsa::{Signature, VerifyingKey};

/// The longest update read: the most an IPv6 packet on Thread holds.
pub const UPDATE_MAX: usize = 1280;

/// The most records an update changes. A device's own has four and up to
/// nine for each service.
const RECORDS_MAX: u16 = 128;

/// The most hosts kept, whose names a lease or a key lease still holds.
pub const HOSTS_MAX: usize = 256;

/// The most services one host has: a Matter device has one for each fabric
/// it is on, and one while it can be paired.
pub const SERVICES_MAX: usize = 32;

/// The most addresses one host has.
pub const ADDRESSES_MAX: usize = 8;

/// The most hosts at one address: a device is one, and has a new name while
/// the one it had before lasts.
pub const NAMES_MAX: usize = 4;

/// The longest text record kept.
pub const TEXT_MAX: usize = 512;

/// The most subtypes kept of one service: a Matter device that can be paired
/// has five, for its two codes, its maker, its kind and how it is paired.
pub const SUBTYPES_MAX: usize = 8;

/// The longest subtype kept, and more than Matter's longest, `_I` and a
/// fabric's sixteen digits.
const SUBTYPE_MAX: usize = 32;

/// How long a registration, and the hold on its name after it, is kept,
/// whatever is asked for: OpenThread's own bounds, in seconds.
const LEASE: std::ops::RangeInclusive<u32> = 30..=27 * 3600;
const KEY_LEASE: std::ops::RangeInclusive<u32> = 30..=189 * 3600;

/// The labels of the one zone a Thread device registers in,
/// `default.service.arpa`.
const ZONE: [&[u8]; 3] = [b"default", b"service", b"arpa"];

/// The key record's flags, protocol and algorithm, then the key: DNSSEC,
/// ECDSA on P-256 with SHA-256 (RFC 6605).
const KEY_LENGTH: usize = 4 + 64;
const DNSSEC: u8 = 3;
const ECDSA_P256: u8 = 13;

/// The signature record's fields before the signer's name, and the
/// signature after it.
const SIGNED_FIELDS: usize = 18;
const SIGNATURE_LENGTH: usize = 64;

/// The option of an OPT record that says a lease (RFC 9664).
const UPDATE_LEASE: u16 = 2;

type Owned = Name<Vec<u8>>;

/// A Matter service a device registered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registered {
    /// Its instance's own label: hexadecimal digits, with a hyphen between
    /// a fabric's and a node's.
    pub instance: String,
    pub kind: Kind,
    /// Its host's own label, where that is a Matter device's: the digits of
    /// an address of its radio's.
    pub host: Option<String>,
    pub port: u16,
    /// Each on the Thread network.
    pub addresses: Vec<Ipv6Addr>,
    /// Its text record, a sequence of strings each after its length.
    pub text: Vec<u8>,
    /// What it is found by beside its kind, each an underscore, then letters
    /// and digits.
    pub subtypes: Vec<String>,
    /// When its lease ends.
    pub until: Instant,
}

/// Which of Matter's services one is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `_matter._tcp`: a device on a fabric.
    Operational,
    /// `_matterc._udp`: a device that can be paired.
    Commissionable,
}

impl Kind {
    /// The two labels of its type.
    pub fn labels(self) -> [&'static str; 2] {
        match self {
            Kind::Operational => ["_matter", "_tcp"],
            Kind::Commissionable => ["_matterc", "_udp"],
        }
    }
}

/// The registrations of one network's devices.
#[derive(Debug, Default)]
pub struct Registry {
    hosts: Vec<Host>,
}

/// A name and the key that holds it, with what is registered under it.
#[derive(Debug)]
struct Host {
    name: Owned,
    key: [u8; 64],
    /// None once its lease has ended or it was taken back.
    addresses: Vec<Ipv6Addr>,
    until: Instant,
    held_until: Instant,
    services: Vec<Service>,
}

#[derive(Debug)]
struct Service {
    instance: Owned,
    /// `None` once it was taken back: its name is held still.
    at: Option<At>,
    until: Instant,
    held_until: Instant,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct At {
    port: u16,
    text: Vec<u8>,
    subtypes: Vec<String>,
}

/// What an update says, and where its signature is, which nothing has
/// checked yet.
struct Unchecked {
    says: Update,
    /// Where the signature's record starts, and its data.
    signed: usize,
    starts: usize,
}

/// One host's registration.
struct Update {
    host: Owned,
    key: [u8; 64],
    addresses: Vec<Ipv6Addr>,
    /// Each service named, `None` for one taken back.
    services: Vec<(Owned, Option<At>)>,
    lease: Lease,
}

#[derive(Clone, Copy)]
struct Lease {
    secs: u32,
    /// Not said by a client that knows only the option's older form, whose
    /// answer then doesn't say it either.
    key_secs: Option<u32>,
}

impl Lease {
    /// What is granted: zero, which takes back, is granted as it is.
    fn granted(self) -> Lease {
        let within = |secs: u32, bounds: &std::ops::RangeInclusive<u32>| match secs {
            0 => 0,
            secs => secs.clamp(*bounds.start(), *bounds.end()),
        };
        let secs = within(self.secs, &LEASE);
        Lease {
            secs,
            key_secs: self
                .key_secs
                .map(|key_secs| within(key_secs, &KEY_LEASE).max(secs)),
        }
    }
}

impl Registry {
    /// Takes the update `message` is, received at `now`, and gives the
    /// answer to send: `None` for what isn't an update. `on_network` says
    /// whether an address is one of the Thread network's.
    pub fn update(
        &mut self,
        message: &[u8],
        now: Instant,
        on_network: impl Fn(&Ipv6Addr) -> bool,
    ) -> Option<Vec<u8>> {
        let read = Message::from_slice(message).ok()?;
        let header = read.header();
        if header.qr() || header.opcode() != Opcode::UPDATE {
            return None;
        }
        let done = if message.len() > UPDATE_MAX {
            Err(Rcode::REFUSED)
        } else {
            Unchecked::read(read, &on_network)
                .and_then(|unchecked| unchecked.checked(read))
                .and_then(|update| self.take(update, now))
        };
        Some(answer(header.id(), done))
    }

    /// The Matter services registered at `now`.
    pub fn matter(&self, now: Instant) -> Vec<Registered> {
        let mut found = Vec::new();
        for host in &self.hosts {
            if host.until <= now || host.addresses.is_empty() {
                continue;
            }
            for service in &host.services {
                let Some(at) = service.at.as_ref().filter(|_| service.until > now) else {
                    continue;
                };
                if let Some((instance, kind)) = matter(&service.instance) {
                    found.push(Registered {
                        instance,
                        kind,
                        host: device(&host.name),
                        port: at.port,
                        addresses: host.addresses.clone(),
                        text: at.text.clone(),
                        subtypes: at.subtypes.clone(),
                        until: service.until.min(host.until),
                    });
                }
            }
        }
        found
    }

    /// Forgets what is no longer held at `now`.
    pub fn expire(&mut self, now: Instant) {
        self.hosts.retain_mut(|host| {
            host.services.retain_mut(|service| {
                if service.until <= now {
                    service.at = None;
                }
                service.held_until > now
            });
            if host.until <= now {
                host.addresses.clear();
            }
            host.held_until > now
        });
    }

    /// When the next thing registered ends, if anything is.
    pub fn ends(&self) -> Option<Instant> {
        self.hosts
            .iter()
            .flat_map(|host| {
                let own = (!host.addresses.is_empty()).then_some(host.until);
                let services = host
                    .services
                    .iter()
                    .filter_map(|service| service.at.as_ref().map(|_| service.until));
                own.into_iter().chain(services).chain([host.held_until])
            })
            .min()
    }

    /// Registers what `update` says, and gives the lease granted.
    fn take(&mut self, update: Update, now: Instant) -> Result<Lease, Rcode> {
        self.expire(now);
        let held = |name: &Owned| {
            self.hosts.iter().any(|host| {
                host.key != update.key
                    && (host.name == *name
                        || host.services.iter().any(|known| known.instance == *name))
            })
        };
        if held(&update.host) || update.services.iter().any(|(name, _)| held(name)) {
            return Err(Rcode::YXDOMAIN);
        }

        let granted = update.lease.granted();
        let key_secs = granted.key_secs.unwrap_or(granted.secs);
        let until = now + Duration::from_secs(granted.secs.into());
        let held_until = now + Duration::from_secs(key_secs.into());
        let known = self.hosts.iter().position(|host| host.name == update.host);
        if granted.secs == 0 {
            // It takes back all it registered. Its names stay its own for
            // as long as it asks, were they its own before.
            if let Some(host) = known.and_then(|at| self.hosts.get_mut(at)) {
                host.addresses.clear();
                host.until = now;
                host.held_until = held_until;
                for service in &mut host.services {
                    service.at = None;
                    service.held_until = held_until;
                }
                self.expire(now);
            }
            return Ok(granted);
        }

        // An address is its first key's until that one's lease ends, as a
        // name is: nobody else says what is there.
        let is_free = |address: &Ipv6Addr| {
            let others = self.hosts.iter().filter(|host| host.name != update.host);
            let there: Vec<_> = others
                .filter(|host| host.addresses.contains(address))
                .collect();
            there.len() < NAMES_MAX && there.iter().all(|host| host.key == update.key)
        };
        let mut addresses = update.addresses;
        addresses.retain(is_free);
        if addresses.is_empty() {
            return Err(Rcode::REFUSED);
        }

        // Only what is registered counts: a device takes a new name each time
        // it can be paired, and one it only holds still makes room for the
        // next.
        let named = |instance: &Owned| update.services.iter().any(|(name, _)| name == instance);
        let kept = known.and_then(|at| self.hosts.get(at)).map_or(0, |host| {
            let live = host.services.iter().filter(|known| known.at.is_some());
            live.filter(|known| !named(&known.instance)).count()
        });
        let new = update.services.iter().filter(|(_, at)| at.is_some());
        if kept + new.count() > SERVICES_MAX {
            return Err(Rcode::SERVFAIL);
        }
        if known.is_none() && self.hosts.len() >= HOSTS_MAX {
            // So does the host that has had nothing registered the longest.
            let empty = self.hosts.iter().enumerate();
            let empty = empty.filter(|(_, host)| host.addresses.is_empty());
            let (oldest, _) = empty
                .min_by_key(|(_, host)| host.until)
                .ok_or(Rcode::SERVFAIL)?;
            self.hosts.remove(oldest);
        }
        // A key that gave its host another name brings its services along.
        for host in &mut self.hosts {
            if host.name != update.host {
                host.services.retain(|known| {
                    update
                        .services
                        .iter()
                        .all(|(name, _)| known.instance != *name)
                });
            }
        }
        let host = match known.and_then(|at| self.hosts.get_mut(at)) {
            Some(host) => host,
            None => {
                self.hosts.push(Host {
                    name: update.host,
                    key: update.key,
                    addresses: Vec::new(),
                    until,
                    held_until,
                    services: Vec::new(),
                });
                self.hosts.last_mut().ok_or(Rcode::SERVFAIL)?
            }
        };
        host.addresses = addresses;
        host.until = until;
        host.held_until = held_until;
        for (instance, at) in update.services {
            host.services.retain(|known| known.instance != instance);
            host.services.push(Service {
                instance,
                at,
                until,
                held_until,
            });
        }
        // The first are those it has said nothing of the longest.
        while host.services.len() > SERVICES_MAX
            && let Some(held) = host.services.iter().position(|known| known.at.is_none())
        {
            host.services.remove(held);
        }
        Ok(granted)
    }
}

/// The instance and kind of a Matter service named `instance`.
fn matter(instance: &Owned) -> Option<(String, Kind)> {
    let mut labels = instance.iter();
    let own = labels.next()?.as_slice();
    let (of, over) = (labels.next()?, labels.next()?);
    let kind = [Kind::Operational, Kind::Commissionable]
        .into_iter()
        .find(|kind| {
            let [own_of, own_over] = kind.labels();
            named(of, own_of.as_bytes()) && named(over, own_over.as_bytes())
        })?;
    let plain = own
        .iter()
        .all(|byte| byte.is_ascii_hexdigit() || *byte == b'-');
    let text = std::str::from_utf8(own).ok()?;
    (plain && own.len() <= 33).then(|| (text.to_string(), kind))
}

/// The own label of `host` if it is one Matter gives a device: twelve or
/// sixteen hexadecimal digits.
fn device(host: &Owned) -> Option<String> {
    let own = host.iter().next()?.as_slice();
    let digits = own.iter().all(u8::is_ascii_hexdigit);
    let text = std::str::from_utf8(own).ok()?;
    (digits && [12, 16].contains(&own.len())).then(|| text.to_string())
}

/// `label` as a subtype that is kept.
fn subtype(label: &Label) -> Option<String> {
    let text = std::str::from_utf8(label.as_slice()).ok()?;
    let own = text.strip_prefix('_')?;
    let plain = !own.is_empty() && own.bytes().all(|byte| byte.is_ascii_alphanumeric());
    (plain && text.len() <= SUBTYPE_MAX).then(|| text.to_string())
}

fn named(label: &Label, name: &[u8]) -> bool {
    label.as_slice().eq_ignore_ascii_case(name)
}

/// The labels of `name` before the zone's, none for one outside it or the
/// zone itself.
fn within(name: &Owned) -> Vec<&Label> {
    let labels: Vec<&Label> = name.iter().filter(|label| !label.is_root()).collect();
    let own = labels.len().saturating_sub(ZONE.len());
    let in_zone = labels.len() > ZONE.len()
        && labels
            .iter()
            .skip(own)
            .zip(ZONE)
            .all(|(label, zone)| named(label, zone));
    if in_zone {
        labels.into_iter().take(own).collect()
    } else {
        Vec::new()
    }
}

/// Whether `text` is strings, each after its length, and nothing else.
fn is_text(mut text: &[u8]) -> bool {
    while let Some((&length, rest)) = text.split_first() {
        let Some(after) = rest.get(usize::from(length)..) else {
            return false;
        };
        text = after;
    }
    true
}

impl Unchecked {
    fn read(
        message: &Message<[u8]>,
        on_network: &impl Fn(&Ipv6Addr) -> bool,
    ) -> Result<Unchecked, Rcode> {
        let malformed = |_| Rcode::FORMERR;
        let counts = message.header_counts();
        if counts.zocount() != 1 {
            return Err(Rcode::FORMERR);
        }
        let zone = message
            .zone()
            .next()
            .ok_or(Rcode::FORMERR)?
            .map_err(malformed)?;
        let labels: Vec<&Label> = zone.qname().iter().filter(|l| !l.is_root()).collect();
        if zone.qtype() != Rtype::SOA
            || zone.qclass() != Class::IN
            || labels.len() != ZONE.len()
            || !labels.iter().zip(ZONE).all(|(label, of)| named(label, of))
        {
            return Err(Rcode::NOTAUTH);
        }
        if counts.prcount() != 0 || counts.adcount() != 2 || counts.upcount() > RECORDS_MAX {
            return Err(Rcode::REFUSED);
        }

        let parts = Parts::read(message)?;
        let mut last = message.additional().map_err(malformed)?;
        let lease = {
            let option = last.next().ok_or(Rcode::FORMERR)?.map_err(malformed)?;
            if option.rtype() != Rtype::OPT || !option.owner().is_root() {
                return Err(Rcode::FORMERR);
            }
            lease(rdata(message, last.pos(), option.rdlen())?)?
        };
        let signed = last.pos();
        let signature = last.next().ok_or(Rcode::FORMERR)?.map_err(malformed)?;
        // Nothing follows what is signed but the signature.
        if signature.rtype() != Rtype::SIG
            || !signature.owner().is_root()
            || last.pos() != message.as_slice().len()
        {
            return Err(Rcode::FORMERR);
        }
        Ok(Unchecked {
            says: parts.whole(lease, on_network)?,
            signed,
            starts: last.pos().saturating_sub(signature.rdlen().into()),
        })
    }

    /// What it says, if its signature is its own key's.
    fn checked(self, message: &Message<[u8]>) -> Result<Update, Rcode> {
        match verified(message, self.signed, self.starts, &self.says.key) {
            Some(true) => Ok(self.says),
            _ => Err(Rcode::REFUSED),
        }
    }
}

/// The data of the record that ends at `end`.
fn rdata(message: &Message<[u8]>, end: usize, length: u16) -> Result<&[u8], Rcode> {
    end.checked_sub(usize::from(length))
        .and_then(|start| message.as_slice().get(start..end))
        .ok_or(Rcode::FORMERR)
}

/// The lease the options of an OPT record ask for.
fn lease(mut options: &[u8]) -> Result<Lease, Rcode> {
    let word = |bytes: &[u8]| Some(u32::from_be_bytes(bytes.try_into().ok()?));
    while let Some((&[a, b, c, d], rest)) = options.split_first_chunk() {
        let length = usize::from(u16::from_be_bytes([c, d]));
        let (value, after) = rest.split_at_checked(length).ok_or(Rcode::FORMERR)?;
        if u16::from_be_bytes([a, b]) == UPDATE_LEASE {
            let (secs, key_secs) = value.split_at_checked(4).ok_or(Rcode::FORMERR)?;
            return Ok(Lease {
                secs: word(secs).ok_or(Rcode::FORMERR)?,
                key_secs: match key_secs {
                    [] => None,
                    key_secs => Some(word(key_secs).ok_or(Rcode::FORMERR)?),
                },
            });
        }
        options = after;
    }
    Err(Rcode::REFUSED)
}

/// Whether the signature record whose data starts at `starts` is `key`'s
/// over the message before `signed`, where that record starts (RFC 2931,
/// 3.1): over its own fields, the signer's name written out whole, and the
/// message as it was before the record was added.
fn verified(message: &Message<[u8]>, signed: usize, starts: usize, key: &[u8; 64]) -> Option<bool> {
    let bytes = message.as_slice();
    let data = bytes.get(starts..)?;
    let (fields, signature) = (
        data.get(..SIGNED_FIELDS)?,
        data.get(data.len().checked_sub(SIGNATURE_LENGTH)?..)?,
    );
    // It covers no type of record, but the message.
    if fields.get(..3)? != [0, 0, ECDSA_P256] {
        return None;
    }
    let mut parser = Parser::from_ref(bytes);
    parser.advance(starts + SIGNED_FIELDS).ok()?;
    let signer = ParsedName::parse(&mut parser).ok()?.to_vec();
    if parser.pos() + SIGNATURE_LENGTH != bytes.len() {
        return None;
    }
    let mut over = [fields, signer.as_slice(), bytes.get(..signed)?].concat();
    // The header's last count, of the records the signature was added to.
    let count = SIGNED_FIELDS + signer.as_slice().len() + 10;
    over.get_mut(count..count + 2)?.copy_from_slice(&[0, 1]);

    let point: Vec<u8> = [&[4], key.as_slice()].concat();
    let key = VerifyingKey::from_sec1_bytes(&point).ok()?;
    let signature = Signature::from_slice(signature).ok()?;
    Some(key.verify(&over, &signature).is_ok())
}

/// An update's records, sorted by what they do.
#[derive(Default)]
struct Parts {
    /// The names whose records are all deleted, as each that is then
    /// registered must be.
    cleared: Vec<Owned>,
    keys: Vec<(Owned, [u8; 64])>,
    addresses: Vec<(Owned, Ipv6Addr)>,
    /// A service's type and its instance, and whether it is taken back.
    points: Vec<(Owned, Owned, bool)>,
    /// An instance's host and port.
    places: Vec<(Owned, Owned, u16)>,
    texts: Vec<(Owned, Vec<u8>)>,
}

impl Parts {
    fn read(message: &Message<[u8]>) -> Result<Parts, Rcode> {
        let malformed = |_| Rcode::FORMERR;
        let mut parts = Parts::default();
        let mut records = message.update().map_err(malformed)?;
        while let Some(record) = records.next() {
            let record = record.map_err(malformed)?;
            let owner: Owned = record.owner().to_vec();
            let data = rdata(message, records.pos(), record.rdlen())?;
            match (record.class(), record.rtype()) {
                (Class::ANY, Rtype::ANY) => {
                    if record.rdlen() != 0 || record.ttl().as_secs() != 0 {
                        return Err(Rcode::FORMERR);
                    }
                    parts.cleared.push(owner);
                }
                (Class::IN, Rtype::KEY) => {
                    let data: &[u8; KEY_LENGTH] = data.try_into().map_err(|_| Rcode::REFUSED)?;
                    let [_, _, DNSSEC, ECDSA_P256, key @ ..] = data else {
                        return Err(Rcode::REFUSED);
                    };
                    parts.keys.push((owner, *key));
                }
                (Class::IN, Rtype::AAAA) => {
                    let read = record
                        .to_record::<Aaaa>()
                        .map_err(malformed)?
                        .ok_or(Rcode::FORMERR)?;
                    parts.addresses.push((owner, read.data().addr()));
                }
                (class @ (Class::IN | Class::NONE), Rtype::PTR) => {
                    let read = record
                        .to_record::<Ptr<ParsedName<_>>>()
                        .map_err(malformed)?
                        .ok_or(Rcode::FORMERR)?;
                    let instance = read.data().ptrdname().to_vec();
                    parts.points.push((owner, instance, class == Class::NONE));
                }
                (Class::IN, Rtype::SRV) => {
                    let read = record
                        .to_record::<Srv<ParsedName<_>>>()
                        .map_err(malformed)?
                        .ok_or(Rcode::FORMERR)?;
                    let host = read.data().target().to_vec();
                    parts.places.push((owner, host, read.data().port()));
                }
                (Class::IN, Rtype::TXT) => {
                    if data.len() > TEXT_MAX {
                        return Err(Rcode::REFUSED);
                    }
                    if !is_text(data) {
                        return Err(Rcode::FORMERR);
                    }
                    parts.texts.push((owner, data.to_vec()));
                }
                // A host's IPv4 address, of no use on Thread.
                (Class::IN, Rtype::A) => {}
                _ => return Err(Rcode::REFUSED),
            }
        }
        Ok(parts)
    }

    /// What `instance` is found by beside its type.
    fn subtypes(&self, instance: &Owned) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        for (of, found_by, taken) in &self.points {
            let labels = within(of);
            let [own, sub, kind @ ..] = labels.as_slice() else {
                continue;
            };
            let of_its_type = within(instance).get(1..).is_some_and(|its| its == kind);
            if *taken || found_by != instance || !named(sub, b"_sub") || !of_its_type {
                continue;
            }
            if let Some(own) = subtype(own)
                && found.len() < SUBTYPES_MAX
                && !found.iter().any(|known| known.eq_ignore_ascii_case(&own))
            {
                found.push(own);
            }
        }
        found
    }

    /// The one host's registration these are, refused when they are
    /// anything more or less.
    fn whole(self, lease: Lease, on_network: &impl Fn(&Ipv6Addr) -> bool) -> Result<Update, Rcode> {
        let mut services: Vec<(Owned, Option<At>)> = Vec::new();
        // A service's own type first, then those it is found by beside.
        for (of, instance, taken) in &self.points {
            let labels = within(of);
            match labels.as_slice() {
                [_, sub, _, _] if named(sub, b"_sub") => continue,
                [_, _] => {}
                _ => return Err(Rcode::REFUSED),
            }
            if !instance.ends_with(of)
                || within(instance).len() != 3
                || services.iter().any(|(known, _)| known == instance)
                || services.len() >= SERVICES_MAX
            {
                return Err(Rcode::REFUSED);
            }
            let mut places = self.places.iter().filter(|(name, ..)| name == instance);
            let mut texts = self.texts.iter().filter(|(name, _)| name == instance);
            let at = match (places.next(), texts.next(), taken) {
                (Some((_, _, port)), Some((_, text)), false) => Some(At {
                    port: *port,
                    text: text.clone(),
                    subtypes: self.subtypes(instance),
                }),
                (None, None, true) => None,
                _ => return Err(Rcode::REFUSED),
            };
            if places.next().is_some() || texts.next().is_some() || !self.cleared.contains(instance)
            {
                return Err(Rcode::REFUSED);
            }
            services.push((instance.clone(), at));
        }
        let is_service = |name: &Owned| services.iter().any(|(known, _)| known == name);
        let of_services = self.places.iter().map(|(name, ..)| name);
        let of_services = of_services.chain(self.texts.iter().map(|(name, _)| name));
        let beside = self
            .points
            .iter()
            .filter(|(of, ..)| within(of).len() == 4)
            .map(|(_, instance, _)| instance);
        if !of_services.chain(beside).all(is_service) {
            return Err(Rcode::REFUSED);
        }

        // A key may be under each service too, always the one.
        let (_, key) = self.keys.first().ok_or(Rcode::REFUSED)?;
        let mut hosts = self.keys.iter().filter(|(name, _)| !is_service(name));
        let (host, _) = hosts.next().ok_or(Rcode::REFUSED)?;
        if hosts.any(|(name, _)| name != host)
            || self.keys.iter().any(|(_, other)| other != key)
            || within(host).len() != 1
            || !self.cleared.contains(host)
            || self.addresses.iter().any(|(name, _)| name != host)
            || self.places.iter().any(|(_, target, _)| target != host)
        {
            return Err(Rcode::REFUSED);
        }
        let mut addresses: Vec<Ipv6Addr> = Vec::new();
        for (_, address) in &self.addresses {
            if on_network(address)
                && !addresses.contains(address)
                && addresses.len() < ADDRESSES_MAX
            {
                addresses.push(*address);
            }
        }
        // One that registers is somewhere on the network.
        if lease.secs != 0 && addresses.is_empty() {
            return Err(Rcode::REFUSED);
        }
        Ok(Update {
            host: host.clone(),
            key: *key,
            addresses,
            services,
            lease,
        })
    }
}

/// The answer to update `id`: the lease granted, or why not.
fn answer(id: u16, done: Result<Lease, Rcode>) -> Vec<u8> {
    const ANSWERS_AN_UPDATE: u8 = 0x80 | 5 << 3;
    let rcode = done.as_ref().err().map_or(0, |rcode| rcode.to_int());
    let mut out = Vec::from(id.to_be_bytes());
    out.extend([ANSWERS_AN_UPDATE, rcode]);
    // No records but, granted, the lease's.
    out.extend([0, 0, 0, 0, 0, 0, 0, u8::from(done.is_ok())]);
    if let Ok(lease) = done {
        let length: u16 = if lease.key_secs.is_some() { 8 } else { 4 };
        out.push(0);
        out.extend(Rtype::OPT.to_int().to_be_bytes());
        out.extend(1232_u16.to_be_bytes());
        out.extend([0; 4]);
        out.extend((4 + length).to_be_bytes());
        out.extend(UPDATE_LEASE.to_be_bytes());
        out.extend(length.to_be_bytes());
        out.extend(lease.secs.to_be_bytes());
        out.extend(lease.key_secs.into_iter().flat_map(u32::to_be_bytes));
    }
    out
}

/// What the fuzz target `registry` (`fuzz/src/registry.rs`) drives: updates,
/// each after its length in two bytes, sent to one registry as they are, and
/// taken by another as if each were signed, which no input a fuzzer finds
/// will be. What is kept is held to what the rest of Jadpo is told of it.
#[doc(hidden)]
pub fn fuzzed(mut data: &[u8], on_network: impl Fn(&Ipv6Addr) -> bool) {
    let (mut sent, mut taken) = (Registry::default(), Registry::default());
    let mut now = Instant::now();
    while let Some((&length, rest)) = data.split_first_chunk() {
        let length = usize::from(u16::from_be_bytes(length)).min(rest.len());
        let (message, after) = rest.split_at(length);
        data = after;
        let answered = sent.update(message, now, &on_network);
        assert!(answered.is_none_or(|answer| answer.len() <= 12 + 11 + 12));
        if let Ok(read) = Message::from_slice(message)
            && let Ok(unchecked) = Unchecked::read(read, &on_network)
        {
            let _ = unchecked.checked(read);
            if let Ok(unchecked) = Unchecked::read(read, &on_network) {
                let _ = taken.take(unchecked.says, now);
            }
        }
        for one in taken.matter(now) {
            assert!(one.instance.len() <= 33 && one.instance.is_ascii());
            assert!(!one.addresses.is_empty() && one.addresses.len() <= ADDRESSES_MAX);
            assert!(one.addresses.iter().all(&on_network));
            assert!(one.text.len() <= TEXT_MAX);
            assert!(one.subtypes.len() <= SUBTYPES_MAX && one.until > now);
        }
        let mut there: HashMap<Ipv6Addr, Vec<[u8; 64]>> = HashMap::new();
        for host in &taken.hosts {
            assert!(host.services.len() <= SERVICES_MAX);
            assert!(host.until <= host.held_until);
            for address in &host.addresses {
                there.entry(*address).or_default().push(host.key);
            }
        }
        for keys in there.values() {
            assert!(keys.len() <= NAMES_MAX, "too many names at one address");
            assert!(keys.iter().all(|key| Some(key) == keys.first()), "two keys");
        }
        assert!(taken.hosts.len() <= HOSTS_MAX);
        now += Duration::from_secs(20);
    }
    taken.expire(now + Duration::from_secs((*KEY_LEASE.end()).into()));
    assert!(taken.hosts.is_empty());
}
