//! What routers and hosts say to each other on a link: router
//! solicitations and advertisements (RFC 4861), with the routes of
//! RFC 4191. Jadpo's own are written here, and everyone else's read.
//!
//! Anything on the home's network can send these, so [`read`] takes only
//! what the RFC lets a neighbour send, keeps no more than [`RANGES`]
//! address ranges of one message, and as many routes, and keeps none of its
//! text: there is none it needs.

use std::net::Ipv6Addr;

/// The longest message read, which no real router's comes near.
pub const MESSAGE_MAX: usize = 2048;

/// The most address ranges kept of one advertisement, and routes.
pub const RANGES: usize = 8;

/// Every host on the link, and every router.
pub const HOSTS: Ipv6Addr = Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 0, 0, 1);
pub const ROUTERS: Ipv6Addr = Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 0, 0, 2);

/// The hop limit these are sent with. A router lowers it, so a message that
/// arrives with it was sent on this link.
pub const HOP_LIMIT: u8 = 255;

const SOLICITATION: u8 = 133;
const ADVERTISEMENT: u8 = 134;

const LINK_ADDRESS: u8 = 1;
const PREFIX_INFORMATION: u8 = 3;
const ROUTE_INFORMATION: u8 = 24;

/// An advertisement's flags: addresses, and other settings, come by DHCPv6;
/// and its sender is a border router of a network such as Thread's
/// (draft-ietf-6man-snac-router-ra-flag).
const MANAGED: u8 = 0x80;
const OTHER: u8 = 0x40;
const BORDER_ROUTER: u8 = 0x02;

/// An address range's flags: it is on this link, and hosts make themselves
/// addresses in it.
const ON_LINK: u8 = 0x80;
const AUTONOMOUS: u8 = 0x40;

/// A route's preference, "low": a host takes any other router's first.
const LOW: u8 = 0b0001_1000;

/// The first half of an address: a network of the length each here has, 64
/// bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Prefix(u64);

impl Prefix {
    pub const LENGTH: u8 = 64;

    pub const fn new(octets: [u8; 8]) -> Prefix {
        Prefix(u64::from_be_bytes(octets))
    }

    pub fn octets(self) -> [u8; 8] {
        self.0.to_be_bytes()
    }

    /// The one `address` is in.
    pub fn of(address: Ipv6Addr) -> Prefix {
        Prefix(u64::try_from(address.to_bits() >> 64).unwrap_or_default())
    }

    /// The address in it whose second half is `host`.
    pub fn address(self, host: u64) -> Ipv6Addr {
        Ipv6Addr::from_bits(u128::from(self.0) << 64 | u128::from(host))
    }

    /// Whether hosts can have addresses in it: it is of the internet's, or
    /// of a site's own (`fc00::/7`).
    pub fn is_for_hosts(self) -> bool {
        self.0 >> 61 == 0b001 || self.is_a_sites()
    }

    /// Whether it is of a site's own, which the internet leads nowhere to.
    pub fn is_a_sites(self) -> bool {
        self.0 >> 57 == 0b111_1110
    }
}

impl std::fmt::Display for Prefix {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.address(0), Prefix::LENGTH)
    }
}

/// An address range a router says hosts on the link make addresses in, with
/// how many seconds they are used for new connections, and at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub prefix: Prefix,
    pub preferred: u32,
    pub valid: u32,
}

/// What a router says of itself and the link.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Advertisement {
    /// How many seconds it is a way to the rest of the internet: none, if
    /// it isn't.
    pub default_for: u16,
    pub managed: bool,
    pub other: bool,
    /// It says it is a border router, of a network such as Thread's.
    pub border_router: bool,
    /// The ranges hosts make addresses in, those it takes back among them.
    pub ranges: Vec<Range>,
    /// The ranges it says are on this link, however hosts there have their
    /// addresses, and those it leads to elsewhere: each with for how many
    /// seconds, none for one it takes back.
    pub near: Vec<(Prefix, u32)>,
    pub routes: Vec<(Prefix, u32)>,
}

/// A message of a neighbour's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// A host asks what routers there are.
    Solicitation,
    Advertisement(Advertisement),
}

/// Reads what came from `from` with `hop_limit`: `None` for anything but a
/// solicitation or an advertisement a neighbour can have sent, whole and as
/// RFC 4861 has them (6.1.1 and 6.1.2). The kernel has checked its sum.
pub fn read(from: Ipv6Addr, hop_limit: u8, message: &[u8]) -> Option<Message> {
    let (&[kind, code, _, _], _) = message.split_first_chunk()?;
    if hop_limit != HOP_LIMIT || code != 0 || message.len() > MESSAGE_MAX {
        return None;
    }
    match kind {
        SOLICITATION if from.is_unicast_link_local() || from.is_unspecified() => {
            for (kind, _) in options(message.get(8..)?)? {
                if kind == LINK_ADDRESS && from.is_unspecified() {
                    return None;
                }
            }
            Some(Message::Solicitation)
        }
        ADVERTISEMENT if from.is_unicast_link_local() => {
            let (head, rest) = message.split_first_chunk::<16>()?;
            let [_, _, _, _, _, flags, high, low, ..] = *head;
            let options = options(rest)?;
            let each = || options.iter().copied();
            Some(Message::Advertisement(Advertisement {
                default_for: u16::from_be_bytes([high, low]),
                managed: flags & MANAGED != 0,
                other: flags & OTHER != 0,
                border_router: flags & BORDER_ROUTER != 0,
                ranges: each().filter_map(range).take(RANGES).collect(),
                near: each().filter_map(near).take(RANGES).collect(),
                routes: each().filter_map(route).take(RANGES).collect(),
            }))
        }
        _ => None,
    }
}

/// A message's options, each its kind and what follows its length: `None`
/// if one of them has no length or runs past the end, which makes nothing
/// of the message to be trusted.
fn options(mut rest: &[u8]) -> Option<Vec<(u8, &[u8])>> {
    let mut options = Vec::new();
    while let [kind, words, ..] = *rest {
        let length = usize::from(words) * 8;
        if length == 0 {
            return None;
        }
        options.push((kind, rest.get(2..length)?));
        rest = rest.get(length..)?;
    }
    rest.is_empty().then_some(options)
}

/// The range an option gives, if it is one hosts here make addresses in.
fn range(option: (u8, &[u8])) -> Option<Range> {
    let (range, flags) = given(option)?;
    let both = ON_LINK | AUTONOMOUS;
    (flags & both == both && range.preferred <= range.valid).then_some(range)
}

/// The one it says is on this link.
fn near(option: (u8, &[u8])) -> Option<(Prefix, u32)> {
    let (range, flags) = given(option)?;
    (flags & ON_LINK != 0).then_some((range.prefix, range.valid))
}

/// The range an option says something of, and its flags.
fn given((kind, option): (u8, &[u8])) -> Option<(Range, u8)> {
    let option: &[u8; 30] = option.try_into().ok()?;
    let [length, flags, ref numbers @ ..] = *option;
    if kind != PREFIX_INFORMATION || length != Prefix::LENGTH {
        return None;
    }
    let word = |at: usize| Some(u32::from_be_bytes(*numbers.get(at..)?.first_chunk()?));
    let prefix = Prefix::new(*numbers.get(12..)?.first_chunk()?);
    let (valid, preferred) = (word(0)?, word(4)?);
    let range = Range {
        prefix,
        preferred,
        valid,
    };
    prefix.is_for_hosts().then_some((range, flags))
}

/// The range an option says its sender leads to, if it is one network's,
/// and for how long (RFC 4191, 2.3).
fn route((kind, option): (u8, &[u8])) -> Option<(Prefix, u32)> {
    let (&[length, _, a, b, c, d], prefix) = option.split_first_chunk()?;
    let prefix = Prefix::new(*prefix.first_chunk()?);
    let is_one = kind == ROUTE_INFORMATION && length == Prefix::LENGTH && prefix.is_for_hosts();
    is_one.then_some((prefix, u32::from_be_bytes([a, b, c, d])))
}

/// Asks the link's routers to say what they are.
pub fn solicitation() -> Vec<u8> {
    vec![SOLICITATION, 0, 0, 0, 0, 0, 0, 0]
}

/// What Jadpo says of itself: a border router, and never a way to the rest
/// of the internet, whatever it is told to say. The kernel puts its sum in.
pub fn advertisement(
    managed: bool,
    other: bool,
    ranges: &[Range],
    routes: &[(Prefix, u32)],
) -> Vec<u8> {
    let mut flags = BORDER_ROUTER;
    for (on, flag) in [(managed, MANAGED), (other, OTHER)] {
        flags |= if on { flag } else { 0 };
    }
    // Zeros after the flags: no default router, and nothing said of the
    // hop limit or of how neighbours are looked for.
    let mut out = vec![ADVERTISEMENT, 0, 0, 0, 0, flags];
    out.resize(16, 0);
    for range in ranges {
        out.extend([PREFIX_INFORMATION, 4, Prefix::LENGTH, ON_LINK | AUTONOMOUS]);
        out.extend(range.valid.to_be_bytes());
        out.extend(range.preferred.to_be_bytes());
        out.extend([0; 4]);
        out.extend(range.prefix.address(0).octets());
    }
    for (prefix, lifetime) in routes {
        out.extend([ROUTE_INFORMATION, 2, Prefix::LENGTH, LOW]);
        out.extend(lifetime.to_be_bytes());
        out.extend(prefix.octets());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROUTER: Ipv6Addr = Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 1);

    fn prefix(text: &str) -> Prefix {
        Prefix::of(text.parse().unwrap())
    }

    /// An advertisement as a home's own router sends it: a default route
    /// for half an hour, the internet's range and one of the site's, its
    /// link address, its MTU and a name server.
    fn routers() -> Vec<u8> {
        let mut message = vec![134, 0, 0x12, 0x34, 64, 0x40, 0x07, 0x08];
        message.extend([0; 8]);
        for (prefix, flags) in [("2001:db8:1:2::", 0xC0), ("fd00:1:2:3::", 0xC0)] {
            message.extend([3, 4, 64, flags]);
            message.extend(7200_u32.to_be_bytes());
            message.extend(3600_u32.to_be_bytes());
            message.extend([0; 4]);
            message.extend(prefix.parse::<Ipv6Addr>().unwrap().octets());
        }
        message.extend([1, 1, 2, 0, 0, 0, 0, 1]);
        message.extend([5, 1, 0, 0, 0, 0, 5, 220]);
        message.extend([25, 3, 0, 0, 0, 0, 7, 8]);
        message.extend(ROUTER.octets());
        message
    }

    fn advertised(message: &[u8]) -> Option<Advertisement> {
        match read(ROUTER, 255, message)? {
            Message::Advertisement(said) => Some(said),
            Message::Solicitation => None,
        }
    }

    #[test]
    fn a_routers_advertisement_reads() {
        let said = advertised(&routers()).unwrap();
        assert_eq!(said.default_for, 1800);
        assert!(said.other && !said.managed && !said.border_router);
        let ranges = ["2001:db8:1:2::", "fd00:1:2:3::"].map(|at| Range {
            prefix: prefix(at),
            preferred: 3600,
            valid: 7200,
        });
        assert_eq!(said.ranges, ranges);
    }

    /// One a router can have sent on, one from an address no neighbour has,
    /// and every message cut short or with an option of no length.
    #[test]
    fn what_a_neighbour_cant_have_sent_is_nothing() {
        let message = routers();
        assert!(read(ROUTER, 254, &message).is_none());
        for from in ["::", "2001:db8::1", "fd00::1", "ff02::1"] {
            assert!(read(from.parse().unwrap(), 255, &message).is_none());
        }
        let whole = [16, 48, 80, 88, 96, 120];
        for length in 0..=message.len() {
            let read = advertised(&message[..length]).is_some();
            assert_eq!(read, whole.contains(&length), "{length}");
        }
        for (at, to) in [(0, 135), (1, 1), (17, 0), (17, 255)] {
            let mut message = routers();
            message[at] = to;
            assert!(advertised(&message).is_none(), "{at}: {to}");
        }
        let mut long = routers();
        long.extend([200, 1, 0, 0, 0, 0, 0, 0].repeat(MESSAGE_MAX / 8));
        assert!(advertised(&long).is_none());
    }

    /// Only a range hosts here make addresses in is one: it is on the link,
    /// whole, theirs to choose from, and of a kind hosts have.
    #[test]
    fn other_ranges_are_left_out() {
        let at = |at: usize, to: u8| {
            let mut message = routers();
            message[at] = to;
            advertised(&message).unwrap().ranges.len()
        };
        assert_eq!(at(18, 63), 1);
        assert_eq!((at(19, 0x40), at(19, 0x80)), (1, 1));
        // Used longer than it is valid.
        assert_eq!(at(24, 1), 1);
        for first in [0x00, 0xFE, 0xFF] {
            assert_eq!(at(32, first), 1, "{first:x}");
        }
        let mut many = routers();
        let range = many[16..48].to_vec();
        many.extend(range.repeat(20));
        assert_eq!(advertised(&many).unwrap().ranges.len(), RANGES);
    }

    /// A route is to one whole network, and one on the link is there
    /// whether or not hosts choose their addresses in it.
    #[test]
    fn routes_and_what_is_on_the_link_read() {
        let route = |length: u8, prefix: &[u8]| {
            let words = u8::try_from(1 + prefix.len() / 8).unwrap();
            let mut message = routers();
            message.extend([24, words, length, 0, 0, 0, 7, 8]);
            message.extend(prefix);
            advertised(&message).unwrap().routes
        };
        let far: [u8; 16] = "fd11:2233:4455:1::".parse::<Ipv6Addr>().unwrap().octets();
        let expected = [(prefix("fd11:2233:4455:1::"), 1800)];
        assert_eq!(route(64, &far[..8]), expected);
        assert_eq!(route(64, &far), expected);
        assert_eq!(route(48, &far[..8]), []);
        assert_eq!(route(64, &[]), []);
        assert_eq!(route(64, &[0; 8]), []);
        let near = |flags: u8| {
            let mut message = routers();
            message[19] = flags;
            let said = advertised(&message).unwrap();
            (said.near.len(), said.ranges.len())
        };
        assert_eq!(
            (near(0xC0), near(0x80), near(0x40)),
            ((2, 2), (2, 1), (1, 1))
        );
        let mut many = routers();
        many.extend([24, 2, 64, 0, 0, 0, 7, 8, 0xFD, 1, 0, 0, 0, 0, 0, 0].repeat(20));
        assert_eq!(advertised(&many).unwrap().routes.len(), RANGES);
    }

    #[test]
    fn a_solicitation_reads_from_a_host_with_no_address_yet() {
        let asks = |from: &str, message: &[u8]| {
            read(from.parse().unwrap(), 255, message) == Some(Message::Solicitation)
        };
        let named = [&solicitation()[..], &[1, 1, 2, 0, 0, 0, 0, 1]].concat();
        assert!(asks("::", &solicitation()) && asks("fe80::2", &named));
        assert!(!asks("::", &named) && !asks("2001:db8::2", &solicitation()));
        assert!(!asks("fe80::2", &solicitation()[..7]));
    }

    /// Jadpo's own, byte for byte.
    #[test]
    fn jadpos_own_is_as_the_rfcs_have_it() {
        let range = Range {
            prefix: prefix("fd01:203:405:708::"),
            preferred: 1800,
            valid: 1800,
        };
        let route = (prefix("fd11:2233:4455:1::"), 1800);
        let message = advertisement(false, false, &[range], &[route]);
        let expected = [
            "8600000000020000", // Neither a default router nor any setting.
            "0000000000000000",
            "030440c000000708", // On the link, and hosts' to use.
            "0000070800000000",
            "fd01020304050708",
            "0000000000000000",
            "1802401800000708", // A route of low preference.
            "fd11223344550001",
        ];
        let written: String = message.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(written, expected.concat());
        let said = advertised(&message).unwrap();
        assert_eq!((said.default_for, said.border_router), (0, true));
        assert_eq!(said.ranges, [range]);
        assert_eq!(
            (said.near, said.routes),
            (vec![(range.prefix, 1800)], vec![route])
        );
        let flagged = advertised(&advertisement(true, true, &[], &[])).unwrap();
        assert!(flagged.managed && flagged.other && flagged.default_for == 0);
    }

    #[test]
    fn a_prefix_shows_as_a_network() {
        let shown = prefix("fd11:2233:4455:1:9::");
        assert_eq!(shown.to_string(), "fd11:2233:4455:1::/64");
        assert_eq!(
            shown.address(9),
            "fd11:2233:4455:1::9".parse::<Ipv6Addr>().unwrap()
        );
    }
}
