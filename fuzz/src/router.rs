//! What anything on a home's network may send a Thread border router of
//! Jadpo's (area 11, "Jadpo as a border router"): messages of routers and
//! hosts, over any stretch of time, after which Jadpo says nothing it may
//! not, no more often than it may, and keeps no more than it may.

use std::net::Ipv6Addr;
use std::time::{Duration, Instant};

use jadpo_thread::border::announce::{Announcer, LIFETIME, Ranges, SPACING, Standing};
use jadpo_thread::border::nd::{self, Prefix, Range};

const OWN: Ipv6Addr = Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 0xA);

/// The longest wait between two messages: past every lifetime there is.
const LONGEST: u64 = 3600;

/// The most messages one input is read as, each a step of the clock.
const MESSAGES: usize = 256;

/// Holds Jadpo to that for `data`: messages, each after a byte for how long
/// before it nothing came, one for who sent it, one for how, and its length
/// in two.
pub fn run(data: &[u8]) {
    let network = Ranges::of([0x11; 8]);
    let start = Instant::now();
    let mut now = start;
    let mut link = Link {
        network,
        announcer: Announcer::new(OWN, 1),
        spoke: None,
        asked: None,
    };
    link.announcer.network(Some(network), now);
    let mut rest = data;
    for _ in 0..MESSAGES {
        let Some((&[wait, from, how, high, low], after)) = rest.split_first_chunk::<5>() else {
            break;
        };
        let length = usize::from(u16::from_be_bytes([high, low])).min(after.len());
        let (message, after) = after.split_at(length);
        rest = after;
        link.passes(&mut now, waited(wait));
        let from = match from {
            0 => OWN,
            1 => Ipv6Addr::UNSPECIFIED,
            2 => Ipv6Addr::LOCALHOST,
            other => Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, other.into()),
        };
        let hop_limit = if how == 1 { 64 } else { 255 };
        link.announcer.heard(from, hop_limit, message, now);
    }
    link.passes(&mut now, Duration::from_secs(60));
    // Taken back as it stops, or by a network of another kind.
    if let Some(goodbye) = link.announcer.stop(now) {
        let said = link.checked(&goodbye);
        assert!(said.iter().all(|(_, lifetime)| *lifetime == 0));
    }
    assert_eq!(link.announcer.standing(), Standing::Idle);
}

/// How long a byte says: tenths of a second at first, then up to an hour.
fn waited(byte: u8) -> Duration {
    match u64::from(byte) {
        tenths @ 0..=99 => Duration::from_millis(tenths * 100),
        more => Duration::from_secs((more - 90) * (more - 90)).min(Duration::from_secs(LONGEST)),
    }
}

struct Link {
    network: Ranges,
    announcer: Announcer,
    /// When Jadpo last announced, and last asked.
    spoke: Option<Instant>,
    asked: Option<Instant>,
}

impl Link {
    /// Lets time pass, sending what is due as it is.
    fn passes(&mut self, now: &mut Instant, time: Duration) {
        let end = *now + time;
        loop {
            self.speaks(*now);
            match self.announcer.next() {
                Some(next) if next < end => {
                    assert!(next > *now, "it never gets on");
                    *now = next;
                }
                _ => break,
            }
        }
        *now = end;
    }

    fn speaks(&mut self, now: Instant) {
        // One question and one announcement at most.
        for turn in 0.. {
            assert!(turn < 3, "it never stops");
            let Some(sending) = self.announcer.poll(now) else {
                break;
            };
            if sending.to == nd::ROUTERS {
                assert_eq!(sending.message, nd::solicitation());
                let apart = self.asked.map(|asked| now - asked);
                assert!(apart.is_none_or(|apart| apart >= Duration::from_secs(1)));
                self.asked = Some(now);
                continue;
            }
            assert_eq!(sending.to, nd::HOSTS);
            let apart = self.spoke.map(|spoke| now - spoke);
            assert!(apart.is_none_or(|apart| apart >= SPACING));
            self.spoke = Some(now);
            self.checked(&sending.message);
            for range in &sending.ranges {
                self.fits(range.prefix, range.preferred, range.valid);
            }
        }
    }

    /// Checks an announcement of Jadpo's, read here from its bytes: each
    /// range or route in it, with how long it is used.
    fn checked(&self, message: &[u8]) -> Vec<(Prefix, u32)> {
        assert!(message.len() <= 1280, "it wouldn't fit any link");
        assert_eq!(message[..2], [134, 0]);
        assert_eq!(message[6..8], [0, 0], "a way to the internet");
        let mut said = Vec::new();
        let mut rest = &message[16..];
        while !rest.is_empty() {
            let (option, after) = rest.split_at(usize::from(rest[1]) * 8);
            rest = after;
            let seconds = |at: usize| u32::from_be_bytes(option[at..at + 4].try_into().unwrap());
            let prefix = |at: usize| Prefix::new(option[at..at + 8].try_into().unwrap());
            assert_eq!(option[2], 64);
            match option[0] {
                3 => {
                    self.fits(prefix(16), seconds(8), seconds(4));
                    said.push((prefix(16), seconds(8)));
                }
                24 => {
                    assert_eq!(prefix(8), self.network.route);
                    assert_eq!(option[3], 0b0001_1000, "ahead of another's");
                    assert!([0, LIFETIME].contains(&seconds(4)));
                    said.push((prefix(8), seconds(4)));
                }
                kind => panic!("an option of kind {kind}"),
            }
        }
        said
    }

    fn fits(&self, range: Prefix, preferred: u32, valid: u32) {
        assert_eq!(range, self.network.range, "another's range");
        assert!(preferred <= valid && valid <= LIFETIME);
    }
}

/// A home's own router, another border router with a lower range and one
/// with a higher, each coming and going, and a host that asks.
pub fn seeds() -> Vec<Vec<u8>> {
    let range = |octets: [u8; 8], preferred: u32| Range {
        prefix: Prefix::new(octets),
        preferred,
        valid: 1800,
    };
    let own = Ranges::of([0x11; 8]);
    let (homes, lower, higher) = (
        [0x20, 0x01, 0x0D, 0xB8, 0, 1, 0, 0],
        [0xFD, 0, 0, 0, 0, 0, 0, 1],
        [0xFD, 0xFF, 0, 0, 0, 0, 0, 1],
    );
    let border = |octets, preferred| {
        nd::advertisement(
            false,
            false,
            &[range(octets, preferred)],
            &[(own.route, 1800)],
        )
    };
    let mut router = nd::advertisement(true, true, &[range(homes, 1800)], &[]);
    router[5] &= !0x02;
    router[6..8].copy_from_slice(&1800_u16.to_be_bytes());
    let sent = |wait: u8, from: u8, how: u8, message: &[u8]| {
        let length = (message.len() as u16).to_be_bytes();
        [&[wait, from, how], &length[..], message].concat()
    };
    let asks = nd::solicitation();
    vec![
        [sent(5, 1, 0, &asks), sent(110, 9, 0, &asks)].concat(),
        [
            sent(20, 9, 0, &router),
            sent(120, 9, 0, &router),
            sent(140, 1, 0, &asks),
        ]
        .concat(),
        [
            sent(110, 9, 0, &border(lower, 1800)),
            sent(60, 9, 0, &border(lower, 0)),
        ]
        .concat(),
        [
            sent(110, 9, 0, &border(higher, 1800)),
            sent(140, 1, 0, &asks),
        ]
        .concat(),
        // Another border router of the same network's, which stops.
        [
            sent(110, 9, 0, &border(own.range.octets(), 1800)),
            sent(60, 9, 0, &border(own.range.octets(), 0)),
        ]
        .concat(),
        // Another program on this machine, there to the end or gone again,
        // and one that isn't a neighbour.
        sent(110, 0, 0, &router),
        [
            sent(110, 0, 0, &router),
            sent(130, 0, 0, &border(lower, 1800)),
        ]
        .concat(),
        sent(20, 9, 1, &router),
    ]
}
