//! A border router's side of the session, for the tests: it takes one
//! code, answers one request with a dataset, and does wrong what a test
//! asks of it. It is written from the same pieces as the client, so what
//! it shows is how the client meets each message; that the two agree with
//! another implementation is shown by the reference handshake and by
//! OpenThread's own border agent (`tools/checks/border_router.py`).
//!
//! crates/jadpo-cli's tests and the fuzz crate take this file too.

use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use jadpo_matter::border_router::dtls::{
    self, Incoming, Keys, Master, Replay, content, handshake, message, plain,
};
use jadpo_matter::border_router::ecjpake::{Exchange, Role};
use jadpo_matter::border_router::wire::{self, Reader};
use sha2::{Digest as _, Sha256};

/// What a server does wrong, or differently.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    #[default]
    Well,
    /// It asks for no cookie first.
    NoCookie,
    /// Its flight comes in pieces, the last first, each twice.
    Pieces,
    /// It drops the first of each thing sent to it.
    Lossy,
    /// It says nothing when the code is wrong.
    Quiet,
    /// It acknowledges the request, and answers after.
    Later,
    /// It has no dataset.
    Empty,
    /// It answers with `4.04`.
    Refuses,
    /// It ends the open session rather than answer.
    Leaves,
    /// It answers for another request, then nothing.
    Another,
    /// Its dataset is one byte longer than one can be.
    Long,
    /// A byte of its `ServerHello`'s keys is changed.
    BadProof,
    /// A byte of its `ServerKeyExchange` is changed.
    BadSecond,
    /// It chooses another cipher suite.
    OtherSuite,
    /// Its `ServerHello` has an extension nobody asked for.
    Unasked,
    /// A `Finished` in the clear comes in the record of its last message.
    Early,
    /// Its `Finished` is another's.
    BadFinished,
    /// It asks for a cookie again and again.
    Cookies,
}

pub fn random(bytes: &mut [u8]) -> bool {
    getrandom::fill(bytes).is_ok()
}

pub struct Server {
    way: Way,
    dataset: Vec<u8>,
    exchange: Exchange,
    own: [u8; 32],
    theirs: [u8; 32],
    transcript: Sha256,
    incoming: Incoming,
    /// The number of this side's next message, and of its next records.
    next: u16,
    plain: u64,
    sealed: u64,
    premaster: Option<[u8; 32]>,
    keys: Option<Keys>,
    master: Option<Master>,
    replay: Replay,
    dropped: usize,
    /// The client's last hello, whose flight is sent again when it is.
    flight: Vec<Vec<u8>>,
    pub open: bool,
    /// The session is over.
    pub over: bool,
    /// How many times a `Finished` has been tried.
    pub tried: usize,
}

const SUITE: [u8; 2] = [0xc0, 0xff];
const VERSION: [u8; 2] = [0xfe, 0xfd];
const COOKIE: [u8; 32] = [7; 32];

impl Server {
    pub fn new(code: &[u8], dataset: &[u8], way: Way) -> Server {
        let mut own = [0; 32];
        assert!(random(&mut own));
        Server {
            way,
            dataset: dataset.to_vec(),
            exchange: Exchange::new(Role::Server, code, &random).unwrap(),
            own,
            theirs: [0; 32],
            transcript: Sha256::new(),
            incoming: Incoming::default(),
            next: 0,
            plain: 0,
            sealed: 0,
            premaster: None,
            keys: None,
            master: None,
            replay: Replay::default(),
            dropped: 0,
            flight: Vec::new(),
            open: false,
            over: false,
            tried: 0,
        }
    }

    /// What it sends back for `datagram`.
    pub fn receive(&mut self, datagram: &[u8]) -> Vec<Vec<u8>> {
        if self.over {
            return Vec::new();
        }
        if self.way == Way::Lossy {
            self.dropped += 1;
            if self.dropped % 2 == 1 {
                return Vec::new();
            }
        }
        let mut out = Vec::new();
        for record in dtls::records(datagram) {
            match (record.epoch, record.kind) {
                (0, content::ALERT) => self.over = true,
                (0, content::HANDSHAKE) => {
                    self.incoming.add(record.body).unwrap();
                    let mut whole = false;
                    while let Some(next) = self.incoming.whole() {
                        whole = true;
                        out.extend(self.message(next.kind, next.number, &next.body));
                    }
                    if !whole && !self.open {
                        out.extend(self.flight.clone());
                    }
                }
                (1, _) => {
                    let Some(keys) = &self.keys else { continue };
                    if !self.replay.fresh(record.sequence) {
                        continue;
                    }
                    let Some(body) = keys.client.open(&record) else {
                        self.tried += 1;
                        self.over = true;
                        if self.way != Way::Quiet {
                            let mut alert = Vec::new();
                            plain(&mut alert, content::ALERT, 0, self.plain, &[2, 20]).unwrap();
                            out.push(alert);
                        }
                        continue;
                    };
                    self.replay.keep(record.sequence);
                    out.extend(self.opened(record.kind, &body));
                }
                _ => {}
            }
        }
        out
    }

    fn opened(&mut self, kind: u8, body: &[u8]) -> Vec<Vec<u8>> {
        match kind {
            content::HANDSHAKE => {
                self.incoming.add(body).unwrap();
                match self.incoming.whole() {
                    Some(next) => self.message(next.kind, next.number, &next.body),
                    // The client's last flight again: this one's was lost.
                    None => self.finish(),
                }
            }
            content::ALERT => {
                self.over = true;
                Vec::new()
            }
            content::DATA => self.asked(body),
            _ => Vec::new(),
        }
    }

    fn message(&mut self, kind: u8, number: u16, body: &[u8]) -> Vec<Vec<u8>> {
        match kind {
            message::CLIENT_HELLO => self.hello(number, body),
            message::CLIENT_KEY => {
                self.transcript.update(handshake(kind, number, body));
                self.exchange.read_round_two(body).unwrap();
                let premaster = self.exchange.premaster().unwrap();
                let master = dtls::master(&premaster, &self.theirs, &self.own).unwrap();
                self.keys = Some(master.keys(&self.theirs, &self.own).unwrap());
                self.master = Some(master);
                self.premaster = Some(*premaster);
                Vec::new()
            }
            message::FINISHED => {
                self.tried += 1;
                let expected = self
                    .master
                    .as_ref()
                    .unwrap()
                    .finished(b"client finished", &self.transcript)
                    .unwrap();
                assert_eq!(body, &expected[..], "the client's Finished");
                self.transcript.update(handshake(kind, number, body));
                self.open = true;
                self.finish()
            }
            other => panic!("the client sent a handshake message of kind {other}"),
        }
    }

    fn hello(&mut self, number: u16, body: &[u8]) -> Vec<Vec<u8>> {
        let mut reader = Reader::new(body);
        assert_eq!(reader.array(), Some(VERSION));
        self.theirs = reader.array().unwrap();
        assert_eq!(reader.short(), Some(&[][..]), "no session to resume");
        let cookie = reader.short().unwrap();
        assert_eq!(reader.long().unwrap()[..2], SUITE);
        assert_eq!(reader.short(), Some(&[0][..]), "no compression");
        if (cookie.is_empty() && self.way != Way::NoCookie) || self.way == Way::Cookies {
            let request = [&VERSION[..], &[32], &COOKIE].concat();
            let request = handshake(message::HELLO_VERIFY, self.next, &request);
            self.next += 1;
            self.flight = vec![self.record(&request)];
            return self.flight.clone();
        }
        assert!(cookie == COOKIE || self.way == Way::NoCookie);
        let mut extensions = Reader::new(reader.long().unwrap());
        assert!(reader.is_empty());
        let mut kinds = Vec::new();
        while !extensions.is_empty() {
            let kind = extensions.u16().unwrap();
            let held = extensions.long().unwrap();
            if kind == 256 {
                self.exchange.read_round_one(held).unwrap();
            }
            kinds.push(kind);
        }
        assert_eq!(kinds, [10, 11, 256]);
        self.transcript = Sha256::new();
        self.transcript
            .update(handshake(message::CLIENT_HELLO, number, body));

        let mut keys = self.exchange.round_one(&random).unwrap();
        if self.way == Way::BadProof {
            // Inside the second proof's response.
            let at = keys.len() - 5;
            keys[at] ^= 1;
        }
        let mut held = Vec::new();
        let mut extend = |kind: u16, bytes: &[u8]| {
            held.extend_from_slice(&kind.to_be_bytes());
            held.extend_from_slice(&wire::u16(bytes.len()));
            held.extend_from_slice(bytes);
        };
        // As Mbed TLS writes them: renegotiation, the keys, the formats.
        extend(0xff01, &[0]);
        extend(256, &keys);
        extend(11, &[1, 0]);
        if self.way == Way::Unasked {
            extend(23, &[]);
        }
        let suite = if self.way == Way::OtherSuite {
            [0xc0, 0xa8]
        } else {
            SUITE
        };
        let hello = [
            &VERSION[..],
            &self.own,
            &[0],
            &suite,
            &[0],
            &wire::u16(held.len()),
            &held,
        ]
        .concat();
        let mut second = self.exchange.round_two(&random).unwrap();
        if self.way == Way::BadSecond {
            let at = second.len() - 5;
            second[at] ^= 1;
        }
        let mut messages = Vec::new();
        for (kind, body) in [
            (message::SERVER_HELLO, hello),
            (message::SERVER_KEY, second),
            (message::SERVER_DONE, Vec::new()),
        ] {
            let whole = handshake(kind, self.next, &body);
            self.next += 1;
            self.transcript.update(&whole);
            messages.push(whole);
        }
        if self.way == Way::Early {
            let last = messages.last_mut().unwrap();
            last.extend(handshake(message::FINISHED, self.next, &[0; 12]));
        }
        self.flight = if self.way == Way::Pieces {
            let mut pieces: Vec<Vec<u8>> = messages.iter().flat_map(|it| cut(it, 100)).collect();
            pieces.reverse();
            pieces
                .iter()
                .flat_map(|piece| [piece, piece])
                .map(|piece| self.record(piece))
                .collect()
        } else {
            messages.iter().map(|it| self.record(it)).collect()
        };
        self.flight.clone()
    }

    fn record(&mut self, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        plain(&mut out, content::HANDSHAKE, 0, self.plain, body).unwrap();
        self.plain += 1;
        out
    }

    fn seal(&mut self, kind: u8, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        self.keys
            .as_ref()
            .unwrap()
            .server
            .seal(&mut out, kind, 1, self.sealed, body)
            .unwrap();
        self.sealed += 1;
        out
    }

    fn finish(&mut self) -> Vec<Vec<u8>> {
        let mut verify = self
            .master
            .as_ref()
            .unwrap()
            .finished(b"server finished", &self.transcript)
            .unwrap()
            .to_vec();
        if self.way == Way::BadFinished {
            verify[0] ^= 1;
        }
        let finished = handshake(message::FINISHED, self.next, &verify);
        let mut out = Vec::new();
        plain(&mut out, content::CIPHER, 0, self.plain, &[1]).unwrap();
        self.plain += 1;
        out.extend(self.seal(content::HANDSHAKE, &finished));
        vec![out]
    }

    fn asked(&mut self, body: &[u8]) -> Vec<Vec<u8>> {
        // A `POST` to `/c/ag` with a token of four bytes, or the
        // acknowledgement of an answer that came later.
        if body.len() == 4 && body[0] == 0x60 {
            return Vec::new();
        }
        assert_eq!(body[..2], [0x44, 0x02]);
        assert_eq!(body[8..], [0xb1, b'c', 0x02, b'a', b'g']);
        let (id, token) = ([body[2], body[3]], &body[4..8]);
        let dataset = match self.way {
            Way::Empty => Vec::new(),
            Way::Long => vec![0; 255],
            _ => self.dataset.clone(),
        };
        let answer = |first: u8, code: u8, id: [u8; 2], token: &[u8], held: &[u8]| {
            let mut out = vec![first, code, id[0], id[1]];
            out.extend_from_slice(token);
            if !held.is_empty() {
                out.push(0xff);
                out.extend_from_slice(held);
            }
            out
        };
        match self.way {
            Way::Later => vec![
                self.seal(content::DATA, &[0x60, 0, id[0], id[1]]),
                self.seal(content::DATA, &answer(0x44, 0x44, [9, 9], token, &dataset)),
            ],
            Way::Refuses => vec![self.seal(content::DATA, &answer(0x64, 0x84, id, token, &[]))],
            Way::Leaves => {
                self.over = true;
                vec![self.seal(content::ALERT, &[1, 0])]
            }
            Way::Another => {
                let other = [token[0] ^ 1, token[1], token[2], token[3]];
                vec![self.seal(content::DATA, &answer(0x64, 0x44, id, &other, &dataset))]
            }
            _ => vec![self.seal(content::DATA, &answer(0x64, 0x44, id, token, &dataset))],
        }
    }
}

/// `message` in pieces of at most `size` bytes.
fn cut(message: &[u8], size: usize) -> Vec<Vec<u8>> {
    let (header, body) = message.split_at(12);
    if body.is_empty() {
        return vec![message.to_vec()];
    }
    body.chunks(size)
        .enumerate()
        .map(|(at, piece)| {
            [
                &header[..6],
                &wire::u24(at * size),
                &wire::u24(piece.len()),
                piece,
            ]
            .concat()
        })
        .collect()
}

/// A border router on this machine alone, on a port of its own.
pub struct Listening {
    pub address: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<(usize, usize)>>,
}

impl Listening {
    /// Takes `code` on 127.0.0.1, one session at a time, and ends the code
    /// with the session, as a border router does.
    pub fn start(code: &[u8], dataset: &[u8], way: Way) -> Listening {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let address = socket.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let mut server = Server::new(code, dataset, way);
        let thread = std::thread::spawn({
            let stop = Arc::clone(&stop);
            move || {
                let (mut from, mut sessions) = (None, 0);
                let mut buffer = [0; 2048];
                while !stop.load(Ordering::Relaxed) {
                    let Ok((length, peer)) = socket.recv_from(&mut buffer) else {
                        continue;
                    };
                    if from != Some(peer) {
                        sessions += 1;
                        from.get_or_insert(peer);
                    }
                    if from == Some(peer) {
                        for datagram in server.receive(&buffer[..length]) {
                            socket.send_to(&datagram, peer).unwrap();
                        }
                    }
                }
                (sessions, server.tried)
            }
        });
        Listening {
            address,
            stop,
            thread: Some(thread),
        }
    }

    /// How many sessions were begun, and how many times a code was tried.
    pub fn stop(mut self) -> (usize, usize) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.take().unwrap().join().unwrap()
    }
}
