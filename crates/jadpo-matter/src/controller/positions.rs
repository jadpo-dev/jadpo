//! Where a sensor says people are (area 11, "Where people are").
//!
//! Matter 1.6 has no way to say it, so each maker's sensors use a cluster
//! of the maker's own. [`SOURCES`] says how each one Jadpo knows is asked
//! and what it sends, and [`report`] makes of it one shape for them all: a
//! report of the made-up cluster [`POSITIONS`], whose one attribute is a
//! list of people, each a struct of [`NUMBER`], [`ACROSS`] and [`AWAY`].
//! From there it is paced, merged and kept as any cluster's report is, and
//! nothing past this module knows whose sensor it was.
//!
//! A source sends its people as an event, and only for a while after it is
//! asked, so it is asked again well before that ends.

use std::time::Duration as StdDuration;

use super::Asking;
use super::subscriptions::Reported;
use crate::tlv::Tlv;

/// The cluster positions are reported under. No device has it, since
/// `0xFFFF`, which it begins with, is no maker's id.
pub const POSITIONS: u32 = 0xFFFF_FC00;

/// Its one attribute: the people, as a list.
pub const PEOPLE: u32 = 0;

/// The fields of each: the sensor's number for them, and how many
/// centimetres they are across from it and away from it.
pub const NUMBER: u8 = 0;
pub const ACROSS: u8 = 1;
pub const AWAY: u8 = 2;

/// The most people taken of one report, several times what a sensor
/// follows.
const MOST: usize = 64;

/// One maker's way of saying where people are.
struct Source {
    cluster: u32,
    /// The event that lists them, and the field of it that is the list.
    event: u32,
    list: u8,
    /// The fields of one of the list that hold its number, and how far
    /// across and away it is in centimetres.
    fields: [u8; 3],
    /// The command that has it send them, whose first field is for how many
    /// seconds.
    ask: u32,
    seconds: u16,
}

const SOURCES: &[Source] = &[
    // Aqara's OccupantLocation cluster, as on its FP400, by the definitions
    // Aqara publishes: `SubscribeLocationData` and its `Location` event.
    Source {
        cluster: 0x115F_FC0C,
        event: 0,
        list: 0,
        fields: [0, 1, 2],
        ask: 0,
        seconds: 3_600,
    },
];

/// How long before a source is asked again, which leaves time to try again
/// before it stops, and how long after it didn't answer.
pub(crate) const AGAIN: StdDuration = StdDuration::from_secs(30 * 60);
pub(crate) const RETRY: StdDuration = StdDuration::from_secs(30);

/// Whether a device's cluster `id` says where people are.
pub fn is_source(id: u32) -> bool {
    SOURCES.iter().any(|source| source.cluster == id)
}

/// The events to subscribe to: each source's cluster and event.
pub(crate) fn events() -> impl Iterator<Item = (u32, u32)> {
    SOURCES.iter().map(|source| (source.cluster, source.event))
}

/// What asks `endpoint`'s source `cluster` to send where people are.
pub(crate) fn asking(endpoint: u16, cluster: u32) -> Option<Asking> {
    let source = SOURCES.iter().find(|source| source.cluster == cluster)?;
    Some(Asking::Invoke {
        endpoint,
        cluster,
        command: source.ask,
        fields: vec![(0, Tlv::Unsigned(u64::from(source.seconds)))],
    })
}

/// What an event says of where people are: `None` for any other event, and
/// for one that isn't as its source writes it, whose people would be wrong.
pub(crate) fn report(endpoint: u16, cluster: u32, event: u32, data: &Tlv) -> Option<Reported> {
    let source = SOURCES
        .iter()
        .find(|source| (source.cluster, source.event) == (cluster, event))?;
    let Some(Tlv::List(items)) = data.field(source.list) else {
        return None;
    };
    if items.len() > MOST {
        return None;
    }
    let mut people = Vec::with_capacity(items.len());
    for item in items {
        let [number, across, away] = source.fields.map(|field| whole(item.field(field)));
        people.push((u8::try_from(number?).ok()?, small(across?)?, small(away?)?));
    }
    // The order a sensor lists them in says nothing.
    people.sort_unstable();
    Some(Reported {
        endpoint,
        cluster: POSITIONS,
        version: None,
        attributes: vec![(
            PEOPLE,
            Tlv::List(
                people
                    .into_iter()
                    .map(|(number, across, away)| {
                        Tlv::Struct(vec![
                            (NUMBER, Tlv::Unsigned(u64::from(number))),
                            (ACROSS, Tlv::Signed(i64::from(across))),
                            (AWAY, Tlv::Signed(i64::from(away))),
                        ])
                    })
                    .collect(),
            ),
        )],
    })
}

fn whole(value: Option<&Tlv>) -> Option<i64> {
    match value? {
        Tlv::Signed(number) => Some(*number),
        Tlv::Unsigned(number) => i64::try_from(*number).ok(),
        _ => None,
    }
}

fn small(number: i64) -> Option<i16> {
    i16::try_from(number).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(number: u64, across: i64, away: i64) -> Tlv {
        Tlv::Struct(vec![
            (0, Tlv::Unsigned(number)),
            (1, Tlv::Signed(across)),
            (2, Tlv::Signed(away)),
            // What else a source says of them is its own.
            (4, Tlv::Signed(2)),
            (7, Tlv::Unsigned(255)),
        ])
    }

    fn located(people: Vec<Tlv>) -> Option<Reported> {
        let data = Tlv::Struct(vec![(0, Tlv::List(people)), (254, Tlv::Unsigned(1))]);
        report(1, 0x115F_FC0C, 0, &data)
    }

    #[test]
    fn a_sources_people_become_positions_in_their_numbers_order() {
        let reported =
            located(vec![person(3, -231, 667), person(0, 141, 108)]).expect("a source's own event");
        assert_eq!((reported.endpoint, reported.cluster), (1, POSITIONS));
        let place = |number, across, away| {
            Tlv::Struct(vec![
                (NUMBER, Tlv::Unsigned(number)),
                (ACROSS, Tlv::Signed(across)),
                (AWAY, Tlv::Signed(away)),
            ])
        };
        assert_eq!(
            reported.attributes,
            vec![(
                PEOPLE,
                Tlv::List(vec![place(0, 141, 108), place(3, -231, 667)])
            )]
        );
        let nobody = located(Vec::new()).expect("no one is there");
        assert_eq!(nobody.attributes, vec![(PEOPLE, Tlv::List(Vec::new()))]);
    }

    #[test]
    fn an_event_that_isnt_as_its_source_writes_it_says_nothing() {
        assert_eq!(located(vec![person(0, 40_000, 1)]), None);
        assert_eq!(located(vec![person(256, 1, 1)]), None);
        assert_eq!(
            located(vec![Tlv::Struct(vec![(0, Tlv::Unsigned(1))])]),
            None
        );
        assert_eq!(located(vec![person(0, 1, 1); MOST + 1]), None);
        let data = Tlv::Struct(vec![(0, Tlv::List(Vec::new()))]);
        assert_eq!(report(1, 0x115F_FC0C, 1, &data), None);
        assert_eq!(report(1, 0x0406, 0, &data), None);
    }

    #[test]
    fn a_source_is_asked_again_before_it_stops() {
        for source in SOURCES {
            assert!(AGAIN * 2 <= StdDuration::from_secs(u64::from(source.seconds)));
            assert!(is_source(source.cluster) && asking(1, source.cluster).is_some());
        }
        assert!(!is_source(POSITIONS));
    }
}
