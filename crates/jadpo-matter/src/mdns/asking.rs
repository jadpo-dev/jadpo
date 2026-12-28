//! Asking the network itself where a device is, beside Bonjour on a Mac.
//!
//! Bonjour lists every device it remembers, those that are gone too, and
//! `astro-dnssd` looks each up in turn, up to five seconds for one that
//! doesn't answer, which is all the time rs-matter gives a search. So the
//! device wanted is asked for by its name, in an mDNS question from a port
//! of its own, which responders answer to that port alone (RFC 6762,
//! section 6.7): it needs no part in port 5353, which Bonjour holds.
//!
//! Anyone on the network may answer, and only the session that follows
//! shows who a device is. So no answer ends a search for good: [`Choice`]
//! gives one that wasn't given last a turn in the next.

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv6Addr, SocketAddr, SocketAddrV6, UdpSocket};
use std::pin::Pin;
use std::task::Poll;
use std::time::{Duration, Instant};

use async_io::Async;
use rs_matter::transport::network::Address;
use rs_matter::transport::network::mdns::{
    MDNS_IPV4_BROADCAST_ADDR, MDNS_IPV6_BROADCAST_ADDR, MDNS_PORT,
};

use super::Interface;
use super::answer::Answer;

/// The types of record asked for: a service's instances, and all there is
/// of one name.
pub(super) const INSTANCES: u16 = 12;
pub(super) const ALL: u16 = 255;

/// How long after each time a question is asked it is asked again, as RFC
/// 6762 spaces them (section 5.2): a search lasts five seconds.
const ASKED_AGAIN: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(2)];

/// The most interfaces asked on.
const INTERFACES: usize = 16;

/// The longest mDNS message (RFC 6762, section 17).
const MESSAGE: usize = 9_000;

/// How many messages are read from a socket before the rest of the
/// controller's thread has a turn, and for how long: however many come,
/// they hold nothing up.
const AT_ONCE: usize = 16;
const REST: Duration = Duration::from_millis(5);

/// The question for the records of type `kind` of `name`, one of Matter's
/// own, whose labels are all short.
pub(super) fn question(name: &str, kind: u16) -> Vec<u8> {
    let mut out = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in name.split('.') {
        out.push(u8::try_from(label.len()).unwrap_or(0));
        out.extend(label.as_bytes());
    }
    out.push(0);
    out.extend(kind.to_be_bytes());
    out.extend(1u16.to_be_bytes());
    out
}

/// A socket the question goes out of on one interface, in one family.
struct Way {
    on: Interface,
    socket: Async<UdpSocket>,
    group: SocketAddr,
}

impl Way {
    fn v4(on: &Interface) -> Option<std::io::Result<Way>> {
        let (own, _) = on.ipv4?;
        let open = || {
            let socket = UdpSocket::bind((own, 0))?;
            socket2::SockRef::from(&socket).set_multicast_if_v4(&own)?;
            Ok(Way {
                on: on.clone(),
                socket: Async::new(socket)?,
                group: (MDNS_IPV4_BROADCAST_ADDR, MDNS_PORT).into(),
            })
        };
        Some(open())
    }

    /// Every interface of a Mac's has a link-local address, which the
    /// system's library leaves out of those it lists.
    fn v6(on: &Interface) -> Option<std::io::Result<Way>> {
        if on.index == 0 {
            return None;
        }
        let open = || {
            let socket = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0))?;
            socket2::SockRef::from(&socket).set_multicast_if_v6(on.index)?;
            Ok(Way {
                on: on.clone(),
                socket: Async::new(socket)?,
                group: SocketAddrV6::new(MDNS_IPV6_BROADCAST_ADDR, MDNS_PORT, 0, on.index).into(),
            })
        };
        Some(open())
    }

    /// Hands `heard` each answer that comes, from a responder on this
    /// interface's own networks (RFC 6762, section 11).
    async fn hear(&self, heard: &impl Fn(IpAddr, Answer)) {
        let mut message = vec![0; MESSAGE];
        loop {
            for _ in 0..AT_ONCE {
                let Ok((len, from)) = self.socket.recv_from(&mut message).await else {
                    break;
                };
                if from.port() == MDNS_PORT
                    && self.on.holds(&Address::Udp(from))
                    && let Some(answer) = message
                        .get(..len)
                        .and_then(|message| Answer::read(message, self.on.index))
                {
                    heard(from.ip(), answer);
                }
            }
            embassy_time::Timer::after(super::embassy(REST)).await;
        }
    }
}

/// Asks `question` on the interface `only`, else on each eligible one, and
/// again while it is waited for, handing `heard` each answer and who sent
/// it. It never ends.
pub(super) async fn ask(question: &[u8], only: Option<&str>, heard: impl Fn(IpAddr, Answer)) {
    let ways: Vec<Way> = super::interfaces(only)
        .unwrap_or_default()
        .iter()
        .take(INTERFACES)
        .flat_map(|on| [Way::v4(on), Way::v6(on)])
        .flatten()
        .filter_map(|way| {
            way.inspect_err(|error| log::debug!("matter: no mDNS question can go: {error}"))
                .ok()
        })
        .collect();
    let asking = async {
        for again in ASKED_AGAIN.iter().map(Some).chain([None]) {
            for way in &ways {
                if let Err(error) = way.socket.get_ref().send_to(question, way.group) {
                    log::debug!(
                        "matter: an mDNS question on {} didn't go: {error}",
                        way.on.name
                    );
                }
            }
            match again {
                Some(again) => embassy_time::Timer::after(super::embassy(*again)).await,
                None => std::future::pending().await,
            }
        }
    };
    let mut hearing: Vec<Pin<Box<_>>> = ways.iter().map(|way| Box::pin(way.hear(&heard))).collect();
    let hearing = std::future::poll_fn(|cx| {
        for way in &mut hearing {
            let _ = way.as_mut().poll(cx);
        }
        Poll::<()>::Pending
    });
    futures_lite::future::zip(asking, hearing).await;
}

/// How long a search waits for other answers before it gives one of
/// Bonjour's, which may be of where the device was before, or the one it
/// gave last time.
pub(crate) const SETTLES: Duration = Duration::from_millis(500);

/// The most responders whose answers a search weighs.
const RESPONDERS: usize = 16;

/// The most devices whose last answer is remembered.
const DEVICES: usize = 512;

/// Who gave an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum By {
    Bonjour,
    Responder(IpAddr),
}

/// The answer last given for each device, by its instance's name.
#[derive(Default)]
pub(super) struct Given(VecDeque<(String, By, Answer)>);

impl Given {
    pub fn last(&self, name: &str) -> Option<(By, Answer)> {
        self.0
            .iter()
            .find(|(of, _, _)| of == name)
            .map(|(_, by, answer)| (*by, answer.clone()))
    }

    pub fn gave(&mut self, name: &str, by: By, answer: Answer) {
        self.0.retain(|(of, _, _)| of != name);
        if self.0.len() >= DEVICES {
            self.0.pop_front();
        }
        self.0.push_back((name.to_string(), by, answer));
    }
}

/// Which of the answers to one search is given: the first a responder
/// sends, or, when there was a search for the device before, one that
/// wasn't given then. That one may have led nowhere, so whoever sends wrong
/// answers costs a try and doesn't have the next as well.
pub(super) struct Choice {
    began: Instant,
    last: Option<(By, Answer)>,
    /// The first answer of each responder.
    heard: Vec<(By, Answer)>,
}

impl Choice {
    pub fn new(began: Instant, last: Option<(By, Answer)>) -> Choice {
        Choice {
            began,
            last,
            heard: Vec::new(),
        }
    }

    /// Notes the first answer of each responder; past [`RESPONDERS`], in
    /// place of one at random, so none keeps the rest out by being first.
    /// Bonjour's first is on the interface it lists a device on first: this
    /// machine's own, whose addresses mean nothing on another, on loopback.
    pub fn hear(&mut self, by: By, answer: Answer) {
        if self.heard.iter().any(|(known, _)| *known == by) {
            return;
        }
        if self.heard.len() < RESPONDERS {
            self.heard.push((by, answer));
            return;
        }
        let at = random(self.heard.len());
        if let Some(place) = self.heard.get_mut(at) {
            *place = (by, answer);
        }
    }

    /// The answer to give at `now`, if it is time: of the best there are,
    /// one at random.
    pub fn due(&self, now: Instant) -> Option<&(By, Answer)> {
        let settled = now.saturating_duration_since(self.began) >= SETTLES;
        let direct = |by: By| matches!(by, By::Responder(_));
        // Not given last, by who sent it or by where it says the device is.
        let new = |(by, answer): &(By, Answer)| {
            self.last
                .as_ref()
                .is_none_or(|(last, gave)| last != by && !same_place(gave, answer))
        };
        let rank = |heard: &(By, Answer)| match (new(heard), direct(heard.0)) {
            (true, true) => 3,
            (true, false) => 2,
            (false, true) => 1,
            (false, false) => 0,
        };
        let best = self.heard.iter().map(rank).max()?;
        if !settled && (best < 3 || self.last.is_some()) {
            return None;
        }
        let best: Vec<_> = self.heard.iter().filter(|one| rank(one) == best).collect();
        best.get(random(best.len())).copied()
    }
}

/// Whether two answers lead to one place. Bonjour gives a device's
/// addresses in an order of its own, and not always all of them.
fn same_place(one: &Answer, other: &Answer) -> bool {
    one.port == other.port && one.addrs.iter().any(|ip| other.addrs.contains(ip))
}

/// A number under `below` at random, `0` when there is none.
fn random(below: usize) -> usize {
    let mut bytes = [0; 8];
    let _ = getrandom::fill(&mut bytes);
    usize::from_ne_bytes(bytes).checked_rem(below).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(port: u16) -> Answer {
        Answer {
            name: "0000000000000001-0000000000000002._matter._tcp.local".to_string(),
            port,
            addrs: vec!["192.0.2.7".parse().unwrap()],
            texts: Vec::new(),
            scope: 4,
        }
    }

    fn responder(last: u8) -> By {
        By::Responder(IpAddr::from([192, 0, 2, last]))
    }

    #[test]
    fn a_question_is_one_for_the_name() {
        assert_eq!(
            question("_matter._tcp.local", INSTANCES),
            b"\0\0\0\0\0\x01\0\0\0\0\0\0\x07_matter\x04_tcp\x05local\0\0\x0c\0\x01"
        );
    }

    #[test]
    fn a_first_search_gives_a_responders_answer_at_once_and_bonjours_after_a_while() {
        let began = Instant::now();
        let mut choice = Choice::new(began, None);
        assert_eq!(choice.due(began + SETTLES), None);
        choice.hear(By::Bonjour, answer(1));
        assert_eq!(choice.due(began), None);
        assert_eq!(choice.due(began + SETTLES), Some(&(By::Bonjour, answer(1))));
        choice.hear(responder(1), answer(2));
        assert_eq!(choice.due(began), Some(&(responder(1), answer(2))));
        assert_eq!(
            choice.due(began + SETTLES),
            Some(&(responder(1), answer(2)))
        );
    }

    #[test]
    fn the_next_search_gives_another_answer_when_there_is_one() {
        let began = Instant::now();
        let last = Some((responder(1), answer(1)));
        // Whoever answered last says something else each time, and first.
        let mut choice = Choice::new(began, last.clone());
        choice.hear(responder(1), answer(3));
        assert_eq!(choice.due(began), None);
        choice.hear(By::Bonjour, answer(5));
        assert_eq!(choice.due(began + SETTLES), Some(&(By::Bonjour, answer(5))));
        choice.hear(responder(2), answer(5));
        assert_eq!(
            choice.due(began + SETTLES),
            Some(&(responder(2), answer(5)))
        );
        // A device that came back on another port, where Bonjour still has
        // it on the old one.
        let mut choice = Choice::new(began, last);
        choice.hear(By::Bonjour, answer(1));
        choice.hear(responder(1), answer(9));
        assert_eq!(
            choice.due(began + SETTLES),
            Some(&(responder(1), answer(9)))
        );
    }

    #[test]
    fn many_responders_neither_grow_a_search_nor_keep_a_later_one_out() {
        let began = Instant::now();
        let given = (0..400)
            .filter(|_| {
                let mut choice = Choice::new(began, Some((By::Bonjour, answer(1))));
                for wrong in 1..=20 {
                    choice.hear(responder(wrong), answer(2));
                }
                choice.hear(responder(99), answer(3));
                assert_eq!(choice.heard.len(), RESPONDERS);
                choice.due(began + SETTLES) == Some(&(responder(99), answer(3)))
            })
            .count();
        // One in sixteen.
        assert!(given > 0);
    }

    #[test]
    fn what_was_given_is_kept_for_a_bounded_number_of_devices() {
        let mut given = Given::default();
        for at in 0..=DEVICES {
            given.gave(&at.to_string(), By::Bonjour, answer(1));
        }
        given.gave("7", responder(1), answer(2));
        assert_eq!(given.0.len(), DEVICES);
        assert_eq!(given.last("0"), None);
        assert_eq!(given.last("7"), Some((responder(1), answer(2))));
    }
}
