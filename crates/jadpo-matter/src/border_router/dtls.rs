//! The session a one-time code opens: the client's side of DTLS 1.2 (RFC
//! 6347, RFC 5246) with the one cipher suite a border router speaks here,
//! `TLS_ECJPAKE_WITH_AES_128_CCM_8`, as OpenThread's border agent serves
//! it over Mbed TLS.
//!
//! **This is hand-written cryptography**, kept to that suite: one curve,
//! one hash, no certificates, resumption, renegotiation or extensions but
//! the four the suite needs. The key exchange is [`super::ecjpake`], and
//! AES-CCM and HMAC are RustCrypto's. It sends and hears datagrams through
//! whoever holds it, so the tests and the fuzz target drive it without a
//! network. What it holds to:
//!
//! - nothing is taken as the border router's until its `Finished` has
//!   shown it holds the same code: until then a message out of order, too
//!   long, or not exactly what the suite sends ends the session;
//! - each record sent has a sequence number of its own, which is its nonce,
//!   a retransmission too, and each heard is opened once ([`Replay`]);
//! - a record whose tag doesn't hold is dropped, as RFC 6347 has it
//!   (4.1.2.7), and what it held is never seen;
//! - every message is bounded ([`MESSAGE_MAX`], [`WINDOW`], [`RECORDS`]);
//! - every secret held here, the cipher's key schedules and the hash's
//!   states among them, is wiped when it is dropped. What RustCrypto works
//!   out on the way isn't: `hmac` leaves the block it pads a key into on
//!   the stack, and `p256` the steps of its arithmetic.

use aes::Aes128;
use ccm::aead::inout::InOutBuf;
use ccm::aead::{AeadInOut as _, KeyInit as _};
use ccm::consts::{U8, U12};
use hmac::{Hmac, Mac as _};
use sha2::{Digest as _, Sha256};
use subtle::ConstantTimeEq as _;
use zeroize::Zeroizing;

use super::ecjpake::{Exchange, Fault, Role};
use super::wire::{self, Reader};
use super::{Random, Refusal};

/// The longest handshake message heard: the longest the suite has, a
/// `ServerHello` with two proved points, is about 400 bytes.
pub const MESSAGE_MAX: usize = 1024;

/// How many handshake messages are kept while an earlier one is waited
/// for: a flight of the suite's has three.
pub const WINDOW: usize = 4;

/// The most records read of one datagram.
pub const RECORDS: usize = 16;

/// DTLS 1.2, and DTLS 1.0, whose number a `HelloVerifyRequest` may have.
const VERSION: [u8; 2] = [0xfe, 0xfd];
const VERSION_OLD: [u8; 2] = [0xfe, 0xff];

/// `TLS_ECJPAKE_WITH_AES_128_CCM_8`.
const SUITE: [u8; 2] = [0xc0, 0xff];
/// `TLS_EMPTY_RENEGOTIATION_INFO_SCSV` (RFC 5746): this client never
/// renegotiates.
const NO_RENEGOTIATION: [u8; 2] = [0x00, 0xff];

/// What a record holds.
pub mod content {
    pub const CIPHER: u8 = 20;
    pub const ALERT: u8 = 21;
    pub const HANDSHAKE: u8 = 22;
    pub const DATA: u8 = 23;
}

/// What a handshake message is.
pub mod message {
    pub const CLIENT_HELLO: u8 = 1;
    pub const SERVER_HELLO: u8 = 2;
    pub const HELLO_VERIFY: u8 = 3;
    pub const SERVER_KEY: u8 = 12;
    pub const SERVER_DONE: u8 = 14;
    pub const CLIENT_KEY: u8 = 16;
    pub const FINISHED: u8 = 20;
}

mod extension {
    pub const GROUPS: u16 = 10;
    pub const POINT_FORMATS: u16 = 11;
    pub const KEYS: u16 = 256;
    pub const RENEGOTIATION: u16 = 0xff01;
}

/// One record of a datagram, its body as it came.
#[derive(Clone, Copy, Debug)]
pub struct Record<'a> {
    pub kind: u8,
    pub epoch: u16,
    pub sequence: u64,
    pub body: &'a [u8],
}

/// The records of `datagram`, up to the first that doesn't read.
pub fn records(datagram: &[u8]) -> impl Iterator<Item = Record<'_>> {
    let mut reader = Reader::new(datagram);
    core::iter::from_fn(move || {
        let kind = reader.u8()?;
        let version: [u8; 2] = reader.array()?;
        if version != VERSION && version != VERSION_OLD {
            return None;
        }
        let epoch = reader.u16()?;
        let [a, b, c, d, e, f] = reader.array()?;
        Some(Record {
            kind,
            epoch,
            sequence: u64::from_be_bytes([0, 0, a, b, c, d, e, f]),
            body: reader.long()?,
        })
    })
    .take(RECORDS)
}

/// A record's epoch and sequence number, eight bytes; `None` past the last
/// a key may be used with.
fn number(epoch: u16, sequence: u64) -> Option<[u8; 8]> {
    if sequence >= 1 << 48 {
        return None;
    }
    Some((u64::from(epoch) << 48 | sequence).to_be_bytes())
}

/// Writes a record whose body is `body` as it stands.
pub fn plain(out: &mut Vec<u8>, kind: u8, epoch: u16, sequence: u64, body: &[u8]) -> Option<()> {
    out.push(kind);
    out.extend_from_slice(&VERSION);
    out.extend_from_slice(&number(epoch, sequence)?);
    out.extend_from_slice(&wire::u16(body.len()));
    out.extend_from_slice(body);
    Some(())
}

type Cipher = ccm::Ccm<Aes128, U8, U12>;

/// The cipher's key schedule and the hash's state, two of which are HMAC's
/// keyed ones, are wiped only with their crates' `zeroize` features on:
/// without either this doesn't compile.
const _: () = {
    const fn wiped<T: zeroize::ZeroizeOnDrop>() {}
    wiped::<Aes128>();
    wiped::<Sha256>();
};

/// The bytes of a record's number and its tag, which a sealed body has
/// before and after what it holds.
const NUMBER: usize = 8;
const TAG: usize = 8;

/// One direction's key: AES-128 in CCM with a tag of eight bytes (RFC
/// 6655), its nonce the direction's four secret bytes and the record's
/// number.
pub struct Seal {
    cipher: Cipher,
    salt: Zeroizing<[u8; 4]>,
}

impl Seal {
    fn new(key: &[u8; 16], salt: &[u8; 4]) -> Seal {
        Seal {
            cipher: Cipher::new(key.into()),
            salt: Zeroizing::new(*salt),
        }
    }

    fn nonce(&self, number: [u8; 8]) -> [u8; 12] {
        let [a, b, c, d] = *self.salt;
        let [e, f, g, h, i, j, k, l] = number;
        [a, b, c, d, e, f, g, h, i, j, k, l]
    }

    /// What a tag covers beside the body: the record's number, what it is
    /// and how long.
    fn beside(number: [u8; 8], kind: u8, length: usize) -> [u8; 13] {
        let [a, b, c, d, e, f, g, h] = number;
        let ([v, w], [x, y]) = (VERSION, wire::u16(length));
        [a, b, c, d, e, f, g, h, kind, v, w, x, y]
    }

    /// Writes a record that holds `body` sealed.
    pub fn seal(
        &self,
        out: &mut Vec<u8>,
        kind: u8,
        epoch: u16,
        sequence: u64,
        body: &[u8],
    ) -> Option<()> {
        let number = number(epoch, sequence)?;
        let mut sealed = body.to_vec();
        let tag = self
            .cipher
            .encrypt_inout_detached(
                &self.nonce(number).into(),
                &Seal::beside(number, kind, body.len()),
                InOutBuf::from(sealed.as_mut_slice()),
            )
            .ok()?;
        plain(
            out,
            kind,
            epoch,
            sequence,
            &[&number[..], &sealed, &tag].concat(),
        )
    }

    /// What `record` holds, when its tag does.
    pub fn open(&self, record: &Record<'_>) -> Option<Zeroizing<Vec<u8>>> {
        let mut reader = Reader::new(record.body);
        // The nonce is the one the record carries, which is its number in
        // every implementation and need not be (RFC 6655, section 3).
        let nonce = reader.array::<NUMBER>()?;
        let sealed = reader.rest();
        let (sealed, tag) = sealed.split_at_checked(sealed.len().checked_sub(TAG)?)?;
        let tag: [u8; TAG] = tag.try_into().ok()?;
        let mut opened = Zeroizing::new(sealed.to_vec());
        self.cipher
            .decrypt_inout_detached(
                &self.nonce(nonce).into(),
                &Seal::beside(
                    number(record.epoch, record.sequence)?,
                    record.kind,
                    sealed.len(),
                ),
                InOutBuf::from(opened.as_mut_slice()),
                &tag.into(),
            )
            .ok()?;
        Some(opened)
    }
}

/// Both directions' keys.
#[derive(Debug)]
pub struct Keys {
    pub client: Seal,
    pub server: Seal,
}

/// TLS 1.2's pseudorandom function with SHA-256 (RFC 5246, section 5),
/// filling `out`.
pub fn prf(secret: &[u8], label: &[u8], seed: &[&[u8]], out: &mut [u8]) -> Option<()> {
    let mac = || Hmac::<Sha256>::new_from_slice(secret).ok();
    let seeded = |mut mac: Hmac<Sha256>| {
        mac.update(label);
        for part in seed {
            mac.update(part);
        }
        Zeroizing::new(<[u8; 32]>::from(mac.finalize().into_bytes()))
    };
    let mut a = seeded(mac()?);
    for piece in out.chunks_mut(32) {
        let mut block = mac()?;
        block.update(&*a);
        let block = seeded(block);
        for (to, from) in piece.iter_mut().zip(block.iter()) {
            *to = *from;
        }
        let mut next = mac()?;
        next.update(&*a);
        a = Zeroizing::new(next.finalize().into_bytes().into());
    }
    Some(())
}

/// The master secret (RFC 5246, section 8.1).
pub fn master(premaster: &[u8; 32], client: &[u8; 32], server: &[u8; 32]) -> Option<Master> {
    let mut master = Zeroizing::new([0; 48]);
    prf(premaster, b"master secret", &[client, server], &mut *master)?;
    Some(Master(master))
}

/// The session's master secret.
pub struct Master(Zeroizing<[u8; 48]>);

impl Master {
    /// Both directions' keys (RFC 5246, section 6.3): two of sixteen bytes,
    /// then the four secret bytes of each nonce.
    pub fn keys(&self, client: &[u8; 32], server: &[u8; 32]) -> Option<Keys> {
        let mut block = Zeroizing::new([0; 40]);
        prf(&*self.0, b"key expansion", &[server, client], &mut *block)?;
        let mut reader = Reader::new(&*block);
        let (client, server) = (
            Zeroizing::new(reader.array::<16>()?),
            Zeroizing::new(reader.array::<16>()?),
        );
        let (own, theirs) = (
            Zeroizing::new(reader.array::<4>()?),
            Zeroizing::new(reader.array::<4>()?),
        );
        Some(Keys {
            client: Seal::new(&client, &own),
            server: Seal::new(&server, &theirs),
        })
    }

    /// What a side's `Finished` holds (RFC 5246, section 7.4.9) after the
    /// messages `transcript` hashed.
    pub fn finished(&self, label: &[u8], transcript: &Sha256) -> Option<Zeroizing<[u8; 12]>> {
        let mut out = Zeroizing::new([0; 12]);
        prf(
            &*self.0,
            label,
            &[&transcript.clone().finalize()],
            &mut *out,
        )?;
        Some(out)
    }
}

/// A handshake message, whole, as it is sent and as the transcript hashes
/// it.
pub fn handshake(kind: u8, number: u16, body: &[u8]) -> Vec<u8> {
    let length = wire::u24(body.len());
    let mut out = Vec::with_capacity(12 + body.len());
    out.push(kind);
    out.extend_from_slice(&length);
    out.extend_from_slice(&number.to_be_bytes());
    out.extend_from_slice(&[0, 0, 0]);
    out.extend_from_slice(&length);
    out.extend_from_slice(body);
    out
}

/// A message still coming in.
#[derive(Debug)]
struct Partial {
    kind: u8,
    bytes: Vec<u8>,
    have: Vec<bool>,
}

/// Puts the other side's handshake messages together and in order.
#[derive(Debug, Default)]
pub struct Incoming {
    next: u16,
    waiting: [Option<Partial>; WINDOW],
}

/// A whole handshake message.
#[derive(Debug)]
pub struct Whole {
    pub kind: u8,
    pub number: u16,
    pub body: Vec<u8>,
}

impl Incoming {
    /// Takes the pieces of messages in a record's `body`. One heard
    /// already, or too far ahead, is passed over.
    pub fn add(&mut self, body: &[u8]) -> Result<(), Refusal> {
        let mut reader = Reader::new(body);
        while !reader.is_empty() {
            let (kind, length, number, from, piece) = piece(&mut reader)
                .ok_or(Refusal::Unreadable("sent a message that is cut short"))?;
            let whole = from
                .checked_add(piece.len())
                .is_some_and(|end| end <= length);
            if length > MESSAGE_MAX || !whole {
                return Err(Refusal::Unreadable(
                    "sent a message that isn't as long as it says",
                ));
            }
            let Some(slot) = number
                .checked_sub(self.next)
                .and_then(|ahead| self.waiting.get_mut(usize::from(ahead)))
            else {
                continue;
            };
            let partial = slot.get_or_insert_with(|| Partial {
                kind,
                bytes: vec![0; length],
                have: vec![false; length],
            });
            if partial.kind != kind || partial.bytes.len() != length {
                continue;
            }
            for ((to, have), byte) in partial
                .bytes
                .iter_mut()
                .zip(&mut partial.have)
                .skip(from)
                .zip(piece)
            {
                *to = *byte;
                *have = true;
            }
        }
        Ok(())
    }

    /// Drops every piece of a message that isn't whole or taken yet.
    fn forget(&mut self) {
        self.waiting = Default::default();
    }

    /// The next message, once all of it has come.
    pub fn whole(&mut self) -> Option<Whole> {
        let [first, ..] = &mut self.waiting;
        if !first.as_ref()?.have.iter().all(|have| *have) {
            return None;
        }
        let whole = first.take()?;
        self.waiting.rotate_left(1);
        let number = self.next;
        self.next = self.next.checked_add(1)?;
        Some(Whole {
            kind: whole.kind,
            number,
            body: whole.bytes,
        })
    }
}

/// A piece of a handshake message: its kind, the message's length and
/// number, where the piece starts, and the piece.
fn piece<'a>(reader: &mut Reader<'a>) -> Option<(u8, usize, u16, usize, &'a [u8])> {
    let (kind, length, number, from) = (reader.u8()?, reader.u24()?, reader.u16()?, reader.u24()?);
    let size = reader.u24()?;
    Some((kind, length, number, from, reader.take(size)?))
}

/// Which sealed records have been heard (RFC 6347, section 4.1.2.6): the
/// highest number, and the 64 up to it.
#[derive(Debug, Default)]
pub struct Replay {
    highest: u64,
    heard: u64,
}

impl Replay {
    /// Whether `sequence` is new. It counts as heard only once
    /// [`Replay::keep`] is told, after its tag held.
    pub fn fresh(&self, sequence: u64) -> bool {
        match self.highest.checked_sub(sequence) {
            None => true,
            Some(behind) => behind < 64 && self.heard & (1 << behind) == 0,
        }
    }

    pub fn keep(&mut self, sequence: u64) {
        if let Some(ahead) = sequence.checked_sub(self.highest).filter(|by| *by > 0) {
            self.heard = u32::try_from(ahead)
                .ok()
                .and_then(|ahead| self.heard.checked_shl(ahead))
                .unwrap_or(0);
            self.highest = sequence;
        }
        if let Some(behind) = self.highest.checked_sub(sequence).filter(|by| *by < 64) {
            self.heard |= 1 << behind;
        }
    }
}

/// How far the handshake has come, by what is waited for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Hello,
    Key,
    Done,
    Finished,
    Open,
}

/// What a datagram came to.
#[derive(Default)]
pub struct Heard {
    /// There is a new flight to send ([`Client::flight`]).
    pub answer: bool,
    /// The session is open: the border router holds the same code.
    pub opened: bool,
    /// What it sent over the open session.
    pub data: Vec<Zeroizing<Vec<u8>>>,
    /// It has ended the session.
    pub ended: bool,
}

/// What was last sent, which is sent again while nothing answers.
enum Flight {
    Hello(Vec<u8>),
    /// `ClientKeyExchange` and `Finished`, a `ChangeCipherSpec` between
    /// them.
    Finish(Vec<u8>, Zeroizing<Vec<u8>>),
}

/// The client's side of a session.
pub struct Client<'a> {
    random: Random<'a>,
    exchange: Exchange,
    /// This side's first round, the same in both hellos.
    round_one: Vec<u8>,
    own: [u8; 32],
    step: Step,
    cookie: bool,
    flight: Flight,
    transcript: Sha256,
    incoming: Incoming,
    /// How many records have gone unsealed, and how many sealed.
    plain: u64,
    sealed: u64,
    keys: Option<Keys>,
    replay: Replay,
    expected: Zeroizing<[u8; 12]>,
    theirs: [u8; 32],
    /// A sealed record's tag didn't hold while `Finished` was waited for:
    /// the two sides' keys differ, as they do when the code is wrong.
    differs: bool,
}

impl core::fmt::Debug for Seal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Seal(<redacted>)")
    }
}

impl core::fmt::Debug for Master {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Master(<redacted>)")
    }
}

impl core::fmt::Debug for Heard {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Heard")
            .field("answer", &self.answer)
            .field("opened", &self.opened)
            .field("ended", &self.ended)
            .finish_non_exhaustive()
    }
}

impl core::fmt::Debug for Client<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Client({:?}, <redacted>)", self.step)
    }
}

/// What can't happen short of the system's generator failing or a counter
/// running out; said as the machine's fault, not the border router's.
pub const OWN: Refusal = Refusal::Machine("the session's keys couldn't be made");

impl<'a> Client<'a> {
    /// A session to be opened with `code`; [`Client::flight`] is its first
    /// message.
    pub fn new(code: &[u8], random: Random<'a>) -> Result<Client<'a>, Refusal> {
        let exchange = Exchange::new(Role::Client, code, random).map_err(|_| OWN)?;
        let round_one = exchange.round_one(random).map_err(|_| OWN)?;
        let mut own = [0; 32];
        if !random(&mut own) {
            return Err(OWN);
        }
        let mut client = Client {
            random,
            exchange,
            round_one,
            own,
            step: Step::Hello,
            cookie: false,
            flight: Flight::Hello(Vec::new()),
            transcript: Sha256::new(),
            incoming: Incoming::default(),
            plain: 0,
            sealed: 0,
            keys: None,
            replay: Replay::default(),
            expected: Zeroizing::new([0; 12]),
            theirs: [0; 32],
            differs: false,
        };
        client.hello(&[]);
        Ok(client)
    }

    /// Writes the `ClientHello`, with the border router's cookie once it
    /// has given one. The transcript starts at the last (RFC 6347, section
    /// 4.2.1).
    fn hello(&mut self, cookie: &[u8]) {
        let mut body = Vec::with_capacity(512);
        body.extend_from_slice(&VERSION);
        body.extend_from_slice(&self.own);
        // No session to resume.
        body.push(0);
        body.push(u8::try_from(cookie.len()).unwrap_or(0));
        body.extend_from_slice(cookie);
        body.extend_from_slice(&[0, 4]);
        body.extend_from_slice(&SUITE);
        body.extend_from_slice(&NO_RENEGOTIATION);
        // No compression.
        body.extend_from_slice(&[1, 0]);
        let mut extensions = Vec::with_capacity(400);
        for (kind, held) in [
            // One group, secp256r1, and uncompressed points.
            (extension::GROUPS, &[0, 2, 0, 23][..]),
            (extension::POINT_FORMATS, &[1, 0]),
            (extension::KEYS, &self.round_one),
        ] {
            extensions.extend_from_slice(&kind.to_be_bytes());
            extensions.extend_from_slice(&wire::u16(held.len()));
            extensions.extend_from_slice(held);
        }
        body.extend_from_slice(&wire::u16(extensions.len()));
        body.extend_from_slice(&extensions);
        let hello = handshake(message::CLIENT_HELLO, u16::from(self.cookie), &body);
        self.transcript = Sha256::new();
        self.transcript.update(&hello);
        self.flight = Flight::Hello(hello);
    }

    /// The datagram to send now, and to send again while nothing answers:
    /// the same messages, in records with numbers of their own.
    pub fn flight(&mut self) -> Result<Vec<u8>, Refusal> {
        let mut out = Vec::with_capacity(512);
        match &self.flight {
            Flight::Hello(hello) => {
                plain(&mut out, content::HANDSHAKE, 0, self.plain, hello).ok_or(OWN)?;
                self.plain += 1;
            }
            Flight::Finish(key, finished) => {
                let seal = &self.keys.as_ref().ok_or(OWN)?.client;
                plain(&mut out, content::HANDSHAKE, 0, self.plain, key).ok_or(OWN)?;
                plain(&mut out, content::CIPHER, 0, self.plain + 1, &[1]).ok_or(OWN)?;
                seal.seal(&mut out, content::HANDSHAKE, 1, self.sealed, finished)
                    .ok_or(OWN)?;
                self.plain += 2;
                self.sealed += 1;
            }
        }
        Ok(out)
    }

    /// Reads a datagram from the border router.
    pub fn receive(&mut self, datagram: &[u8]) -> Result<Heard, Refusal> {
        let mut heard = Heard::default();
        for record in records(datagram) {
            if heard.ended {
                break;
            }
            match (record.epoch, self.step) {
                (0, Step::Open) | (2.., _) => {}
                (0, _) => self.unsealed(&record, &mut heard)?,
                (1, _) => self.unseal(&record, &mut heard)?,
            }
        }
        Ok(heard)
    }

    /// A record before the keys are in use.
    fn unsealed(&mut self, record: &Record<'_>, heard: &mut Heard) -> Result<(), Refusal> {
        match record.kind {
            content::ALERT if ends(record.body) => Err(match (self.step, record.body) {
                // It read our `Finished` with the keys its own code gave,
                // and they aren't ours: `bad_record_mac`, as Mbed TLS
                // says it, `handshake_failure` or `decrypt_error`.
                (Step::Finished, [_, 20 | 40 | 51]) => Refusal::Code,
                _ => Refusal::Ended,
            }),
            // Its own `Finished` comes sealed.
            content::HANDSHAKE if self.step != Step::Finished => {
                self.incoming.add(record.body)?;
                self.messages(heard)?;
                // Nothing said in the clear counts as said under the keys.
                if self.step == Step::Finished {
                    self.incoming.forget();
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// A record sealed with the session's keys.
    fn unseal(&mut self, record: &Record<'_>, heard: &mut Heard) -> Result<(), Refusal> {
        let Some(keys) = &self.keys else {
            return Ok(());
        };
        if !self.replay.fresh(record.sequence) {
            return Ok(());
        }
        let Some(body) = keys.server.open(record) else {
            self.differs |= self.step == Step::Finished;
            return Ok(());
        };
        self.replay.keep(record.sequence);
        match (record.kind, self.step) {
            (content::HANDSHAKE, Step::Finished) => {
                self.incoming.add(&body)?;
                self.messages(heard)?;
            }
            (content::ALERT, _) if ends(&body) => heard.ended = true,
            (content::DATA, Step::Open) => heard.data.push(body),
            _ => {}
        }
        Ok(())
    }

    /// Takes each handshake message that has come whole.
    fn messages(&mut self, heard: &mut Heard) -> Result<(), Refusal> {
        while let Some(whole) = self.incoming.whole() {
            match (whole.kind, self.step) {
                (message::HELLO_VERIFY, Step::Hello) if !self.cookie => {
                    let cookie = cookie_asked(&whole.body)
                        .ok_or(Refusal::Unreadable("sent a first answer that doesn't read"))?;
                    self.cookie = true;
                    self.hello(cookie);
                    heard.answer = true;
                    // The transcript leaves the request out.
                    continue;
                }
                (message::SERVER_HELLO, Step::Hello) => {
                    let (theirs, round_one) = server_hello(&whole.body)?;
                    self.theirs = theirs;
                    self.exchange.read_round_one(round_one).map_err(fault)?;
                    self.step = Step::Key;
                }
                (message::SERVER_KEY, Step::Key) => {
                    self.exchange.read_round_two(&whole.body).map_err(fault)?;
                    self.step = Step::Done;
                }
                (message::SERVER_DONE, Step::Done) if whole.body.is_empty() => {
                    self.step = Step::Finished;
                }
                (message::FINISHED, Step::Finished) => {
                    if !bool::from(whole.body.as_slice().ct_eq(&self.expected[..])) {
                        return Err(Refusal::Code);
                    }
                    self.step = Step::Open;
                    heard.opened = true;
                    continue;
                }
                _ => {
                    return Err(Refusal::Unreadable("sent a message out of turn"));
                }
            }
            self.transcript
                .update(handshake(whole.kind, whole.number, &whole.body));
            if self.step == Step::Finished {
                self.finish()?;
                heard.answer = true;
                // The next comes sealed, whatever came with this one.
                break;
            }
        }
        Ok(())
    }

    /// Makes the session's keys and this side's last flight.
    fn finish(&mut self) -> Result<(), Refusal> {
        let round_two = self.exchange.round_two(self.random).map_err(fault)?;
        let premaster = self.exchange.premaster().map_err(fault)?;
        let number = u16::from(self.cookie) + 1;
        let key = handshake(message::CLIENT_KEY, number, &round_two);
        self.transcript.update(&key);
        let master = master(&premaster, &self.own, &self.theirs).ok_or(OWN)?;
        self.keys = Some(master.keys(&self.own, &self.theirs).ok_or(OWN)?);
        let own = master
            .finished(b"client finished", &self.transcript)
            .ok_or(OWN)?;
        let finished = Zeroizing::new(handshake(message::FINISHED, number + 1, &*own));
        self.transcript.update(&*finished);
        self.expected = master
            .finished(b"server finished", &self.transcript)
            .ok_or(OWN)?;
        self.flight = Flight::Finish(key, finished);
        Ok(())
    }

    /// `data` for the border router, over the open session.
    pub fn send(&mut self, data: &[u8]) -> Result<Vec<u8>, Refusal> {
        self.sealed(content::DATA, data)
    }

    /// What ends the session: over it when it is open, so the border router
    /// stops taking the code; in the clear before that, so it doesn't wait
    /// for the rest.
    pub fn close(&mut self) -> Result<Vec<u8>, Refusal> {
        if self.step == Step::Open {
            // A warning, `close_notify`.
            return self.sealed(content::ALERT, &[1, 0]);
        }
        let mut out = Vec::new();
        // Fatal, `handshake_failure`.
        plain(&mut out, content::ALERT, 0, self.plain, &[2, 40]).ok_or(OWN)?;
        self.plain += 1;
        Ok(out)
    }

    fn sealed(&mut self, kind: u8, body: &[u8]) -> Result<Vec<u8>, Refusal> {
        let keys = self
            .keys
            .as_ref()
            .filter(|_| self.step == Step::Open)
            .ok_or(OWN)?;
        let mut out = Vec::with_capacity(body.len() + 29);
        keys.client
            .seal(&mut out, kind, 1, self.sealed, body)
            .ok_or(OWN)?;
        self.sealed += 1;
        Ok(out)
    }

    /// Why nothing more came of the handshake, given whether anything had
    /// `answered`.
    pub fn silent(&self, answered: bool) -> Refusal {
        match (self.differs, answered, self.step) {
            (true, ..) => Refusal::Code,
            (_, false, _) => Refusal::Silent,
            (_, _, Step::Finished) => Refusal::Stopped,
            _ => Refusal::Ended,
        }
    }
}

/// Whether an alert ends the session: any that is fatal, and
/// `close_notify`.
fn ends(alert: &[u8]) -> bool {
    matches!(alert, [2, _] | [_, 0])
}

fn fault(fault: Fault) -> Refusal {
    match fault {
        Fault::Malformed => Refusal::Unreadable("sent keys that don't read"),
        Fault::Point => Refusal::Unreadable("sent a key that isn't one"),
        Fault::Proof => Refusal::Unreadable("didn't prove one of its keys"),
        Fault::Echo => Refusal::Unreadable("sent back a key it had been sent"),
        Fault::Random | Fault::Order => OWN,
    }
}

/// The cookie of a `HelloVerifyRequest`.
fn cookie_asked(body: &[u8]) -> Option<&[u8]> {
    let mut reader = Reader::new(body);
    let version: [u8; 2] = reader.array()?;
    let cookie = reader.short()?;
    let read = version == VERSION || version == VERSION_OLD;
    (read && !cookie.is_empty() && reader.is_empty()).then_some(cookie)
}

/// The random bytes and the first round a `ServerHello` holds, when it
/// chose the suite, and no extension but those this client asked for.
fn server_hello(body: &[u8]) -> Result<([u8; 32], &[u8]), Refusal> {
    const CUT: Refusal = Refusal::Unreadable("sent a hello that doesn't read");
    let mut reader = Reader::new(body);
    if reader.array() != Some(VERSION) {
        return Err(Refusal::Unreadable("doesn't speak DTLS 1.2"));
    }
    let random = reader.array().ok_or(CUT)?;
    let session = reader.short().ok_or(CUT)?;
    if session.len() > 32 {
        return Err(CUT);
    }
    let (suite, compression) = (reader.array(), reader.u8());
    if suite != Some(SUITE) || compression != Some(0) {
        return Err(Refusal::Unreadable("chose another kind of session"));
    }
    let mut extensions = Reader::new(reader.long().ok_or(CUT)?);
    if !reader.is_empty() {
        return Err(CUT);
    }
    let (mut keys, mut formats, mut renegotiation) = (None, false, false);
    while !extensions.is_empty() {
        let kind = extensions.u16().ok_or(CUT)?;
        let held = extensions.long().ok_or(CUT)?;
        let again = match kind {
            extension::KEYS => keys.replace(held).is_some(),
            // Uncompressed points are among those it reads.
            extension::POINT_FORMATS => {
                if !Reader::new(held).short().is_some_and(|it| it.contains(&0)) {
                    return Err(CUT);
                }
                core::mem::replace(&mut formats, true)
            }
            // Nothing was agreed before (RFC 5746, section 3.4).
            extension::RENEGOTIATION => {
                if held != [0] {
                    return Err(CUT);
                }
                core::mem::replace(&mut renegotiation, true)
            }
            _ => {
                return Err(Refusal::Unreadable(
                    "sent a hello with a part never asked for",
                ));
            }
        };
        if again {
            return Err(CUT);
        }
    }
    Ok((random, keys.ok_or(CUT)?))
}
