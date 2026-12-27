//! Reading a Thread network's dataset from its border router (area 11,
//! "Through a border router on your network"; chunk MT10): the border
//! router's app shows a one-time code, which `jadpo thread dataset fetch`
//! asks for, and the code opens a secure session with the border router
//! (Thread 1.4's credential sharing, as OpenThread's border agent serves
//! it).
//!
//! - [`find()`] looks for the border routers that take a code now, over
//!   mDNS. [`networks`] looks for every one, for `jadpo thread`.
//! - [`dataset`] opens the session, [`dtls`], whose key exchange is
//!   [`ecjpake`], and asks for the dataset over it, [`coap`].
//!
//! A border router stops taking a code after a few tries, so one is tried
//! once: another address is tried only when nothing at all answered at
//! the last, before the code was used. The code, the session's keys and
//! the dataset are in memory that is wiped when it is dropped, and no
//! [`Refusal`] has any of them, or a word of the border router's.
//!
//! Only `jadpo` itself has this, behind the feature `border-router`: an app
//! that runs has no use for it, so its build leaves it out.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

#[doc(hidden)]
pub mod coap;
#[doc(hidden)]
pub mod dtls;
#[doc(hidden)]
pub mod ecjpake;
mod find;
#[doc(hidden)]
pub mod wire;

pub use find::{BorderRouter, Found, find, networks};
#[doc(hidden)]
pub use find::{Seen, addresses_kept};

use jadpo_std::matter::dataset::MAX_BYTES;

/// Fills bytes from the system's generator; `false` when it can't.
pub type Random<'a> = &'a dyn Fn(&mut [u8]) -> bool;

/// How long a border router has to answer at all at one address.
const FIRST: Duration = Duration::from_secs(6);

/// How long the session may take to open once something has answered; a
/// small border router works on each step for seconds.
const OPEN: Duration = Duration::from_secs(20);

/// How long the open session has to give the dataset.
const ANSWER: Duration = Duration::from_secs(10);

/// How long after a message is first sent it is sent again; each time
/// after that is twice as long.
const AGAIN: Duration = Duration::from_secs(1);

/// The longest datagram read; what a border router sends fits one of an
/// Ethernet frame's 1,500.
const DATAGRAM: usize = 2048;

/// Why no dataset was read. None says anything of the code, the keys or
/// the dataset, and none quotes the border router.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The code isn't the one it shows.
    Code,
    /// Nothing answered.
    Silent,
    /// It stopped answering once the code had been tried.
    Stopped,
    /// It ended the session before it gave the dataset.
    Ended,
    /// What it said isn't what a border router says; how, in a sentence
    /// that starts after "it".
    Unreadable(&'static str),
    /// It wouldn't give its dataset.
    Refused,
    /// It has no dataset, so no Thread network.
    Empty,
    /// This machine couldn't reach it: the system's own words.
    Network(String),
    /// This machine's fault: its generator gave nothing.
    Machine(&'static str),
}

/// A one-time code as it was typed, wiped when it is dropped.
pub struct OneTimeCode(Zeroizing<Vec<u8>>);

impl core::fmt::Debug for OneTimeCode {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("OneTimeCode(<redacted>)")
    }
}

/// Why a text can't be a one-time code; nothing the text says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeError {
    /// Shorter or longer than a code is.
    Length,
    /// It has a character no code has.
    Character,
    /// Its last digit doesn't check the eight before it.
    Mistyped,
}

impl OneTimeCode {
    /// The shortest and longest a border router shows. Thread's own are
    /// nine digits; OpenThread takes any text of these lengths.
    pub const LENGTHS: core::ops::RangeInclusive<usize> = 6..=ecjpake::CODE_MAX;

    /// Reads a code as it was typed. Digits may be grouped with spaces or
    /// hyphens, as an app shows them. Nine digits are Thread's own code,
    /// whose last is a check digit (Verhoeff's), so a slip is told from a
    /// refusal before it costs one of the border router's few tries.
    pub fn read(typed: &str) -> Result<OneTimeCode, CodeError> {
        let typed = typed.trim();
        let grouped = |byte: &u8| matches!(byte, b' ' | b'-');
        let digits = typed
            .bytes()
            .all(|byte| byte.is_ascii_digit() || grouped(&byte));
        let mut code = Zeroizing::new(Vec::with_capacity(typed.len()));
        code.extend(typed.bytes().filter(|byte| !(digits && grouped(byte))));
        if !code.iter().all(u8::is_ascii_graphic) {
            return Err(CodeError::Character);
        }
        if !OneTimeCode::LENGTHS.contains(&code.len()) {
            return Err(CodeError::Length);
        }
        let checked = |code: &[u8]| core::str::from_utf8(code).is_ok_and(verhoeff::validate);
        if digits && code.len() == 9 && !checked(&code) {
            return Err(CodeError::Mistyped);
        }
        Ok(OneTimeCode(code))
    }
}

/// Reads the dataset of `router`'s network with the one-time code it
/// shows, as the border router wrote it: the caller checks it as any other
/// dataset. Blocks for as long as the border router takes, about a minute
/// at most.
pub fn dataset(router: &Found, code: &OneTimeCode) -> Result<Zeroizing<Vec<u8>>, Refusal> {
    let random = |bytes: &mut [u8]| getrandom::fill(bytes).is_ok();
    let mut refused = None;
    for address in &router.addresses {
        let why = match Session::new(*address, code, &random) {
            Err(why) => why,
            Ok(mut session) => match session.open() {
                Ok(()) => return session.ask(),
                // The border router has heard of the code: another address
                // would be another of its tries.
                Err(why) if session.answered => return Err(why),
                Err(why) => why,
            },
        };
        if refused.is_none() || why == Refusal::Silent {
            refused = Some(why);
        }
    }
    Err(refused.unwrap_or(Refusal::Silent))
}

/// A session with the border router at one address.
struct Session<'a> {
    socket: UdpSocket,
    client: dtls::Client<'a>,
    random: Random<'a>,
    buffer: Zeroizing<Vec<u8>>,
    /// Whether anything there speaks DTLS.
    answered: bool,
}

impl Drop for Session<'_> {
    /// Says the session is over, so the border router needn't wait for
    /// more; it was heard or it wasn't.
    fn drop(&mut self) {
        if let Ok(last) = self.client.close() {
            let _ = self.socket.send(&last);
        }
    }
}

impl<'a> Session<'a> {
    fn new(
        address: SocketAddr,
        code: &OneTimeCode,
        random: Random<'a>,
    ) -> Result<Session<'a>, Refusal> {
        let any: SocketAddr = if address.is_ipv4() {
            (Ipv4Addr::UNSPECIFIED, 0).into()
        } else {
            (Ipv6Addr::UNSPECIFIED, 0).into()
        };
        // Connected, so the system passes over whatever another address
        // sends.
        let socket = UdpSocket::bind(any)
            .and_then(|socket| socket.connect(address).map(|()| socket))
            .map_err(|error| Refusal::Network(error.to_string()))?;
        Ok(Session {
            socket,
            client: dtls::Client::new(&code.0, random)?,
            random,
            buffer: Zeroizing::new(vec![0; DATAGRAM]),
            answered: false,
        })
    }

    /// Opens the session: the handshake, each flight sent again while
    /// nothing answers it.
    fn open(&mut self) -> Result<(), Refusal> {
        let mut wait = AGAIN;
        let mut until = Instant::now() + FIRST;
        let flight = self.client.flight()?;
        self.send(&flight)?;
        let mut again = Instant::now() + wait;
        loop {
            let now = Instant::now();
            if now >= until {
                return Err(self.client.silent(self.answered));
            }
            let mut send = false;
            if now >= again {
                wait *= 2;
                send = true;
            } else if let Some(length) = self.hear(again.min(until))? {
                let datagram = self.buffer.get(..length).unwrap_or_default();
                if !self.answered && dtls::records(datagram).next().is_some() {
                    self.answered = true;
                    until = now + OPEN;
                }
                let heard = self.client.receive(datagram)?;
                if heard.opened {
                    return Ok(());
                }
                if heard.ended {
                    return Err(Refusal::Ended);
                }
                if heard.answer {
                    wait = AGAIN;
                    send = true;
                }
            }
            if send {
                let flight = self.client.flight()?;
                self.send(&flight)?;
                again = Instant::now() + wait;
            }
        }
    }

    /// Asks for the dataset, over the open session.
    fn ask(&mut self) -> Result<Zeroizing<Vec<u8>>, Refusal> {
        let (mut id, mut token) = ([0; 2], [0; 4]);
        if !(self.random)(&mut id) || !(self.random)(&mut token) {
            return Err(dtls::OWN);
        }
        let request = coap::request(id, token);
        let until = Instant::now() + ANSWER;
        let mut wait = AGAIN;
        // `None` once the border router says it has the request.
        let mut again = Some(Instant::now());
        loop {
            let now = Instant::now();
            if now >= until {
                return Err(Refusal::Stopped);
            }
            if again.is_some_and(|again| now >= again) {
                let sealed = self.client.send(&request)?;
                self.send(&sealed)?;
                again = Some(now + wait);
                wait *= 2;
            }
            let Some(length) = self.hear(again.unwrap_or(until).min(until))? else {
                continue;
            };
            let datagram = self.buffer.get(..length).unwrap_or_default();
            let heard = self.client.receive(datagram)?;
            for message in &heard.data {
                match coap::reply(message, id, token) {
                    coap::Reply::Other => {}
                    coap::Reply::Later => again = None,
                    coap::Reply::Refused => return Err(Refusal::Refused),
                    coap::Reply::Answer(held, acknowledge) => {
                        if let Some(acknowledge) = acknowledge {
                            let sealed = self.client.send(&acknowledge)?;
                            self.send(&sealed)?;
                        }
                        return match held.len() {
                            0 => Err(Refusal::Empty),
                            1..=MAX_BYTES => Ok(Zeroizing::new(held.to_vec())),
                            _ => Err(Refusal::Unreadable("sent a dataset longer than one can be")),
                        };
                    }
                }
            }
            if heard.ended {
                return Err(Refusal::Ended);
            }
        }
    }

    fn send(&self, datagram: &[u8]) -> Result<(), Refusal> {
        match self.socket.send(datagram) {
            Ok(_) => Ok(()),
            // Said of an earlier datagram: nothing takes the port.
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => Ok(()),
            Err(error) => Err(Refusal::Network(error.to_string())),
        }
    }

    /// The length of the next datagram, now in the buffer; `None` when
    /// none has come by `until`.
    fn hear(&mut self, until: Instant) -> Result<Option<usize>, Refusal> {
        use std::io::ErrorKind;

        let left = until
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(1));
        let heard = self
            .socket
            .set_read_timeout(Some(left))
            .and_then(|()| self.socket.recv(&mut self.buffer));
        match heard {
            Ok(length) => Ok(Some(length)),
            Err(error) => match error.kind() {
                ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted => Ok(None),
                // Nothing takes the port: it no longer has a code, or it
                // has gone.
                ErrorKind::ConnectionRefused if self.answered => Err(Refusal::Ended),
                ErrorKind::ConnectionRefused => Err(Refusal::Silent),
                _ => Err(Refusal::Network(error.to_string())),
            },
        }
    }
}
