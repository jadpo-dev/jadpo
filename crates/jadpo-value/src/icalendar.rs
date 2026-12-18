//! `icalendar.write` (area 19, "Calendar files"; chunk L2c): a map of
//! `CalendarEvent`s by the `Uuid` the app keeps each by, and the instant
//! it last changed them, as RFC 5545's `VCALENDAR`, in UTF-8. The text is
//! `jadpo_std::standard::calendar_file`'s; what is worked out here is each
//! zone's `VTIMEZONE`, from the time zone database `temporal` reads.
//!
//! A zone's observances run from the first instant a timed event in it
//! starts to the last one ends: for a recurrence, its last occurrence's
//! end when it has one, and for one that never ends, through 2037. A
//! calendar that knows the zone by its IANA name reads its rules from its
//! own database; the `VTIMEZONE` is for one that doesn't, and RFC 5545
//! asks for one for each `TZID` (3.2.19).

use std::collections::BTreeMap;
use std::rc::Rc;

use jadpo_std::standard::calendar_file::{self, ZoneRules};
use jadpo_std::standard::events::{Event, When};

use crate::{Fault, Value, temporal};

/// The first instant of 2038, 2038-01-01T00:00:00Z: how far a zone's
/// changes are written for a recurrence that never ends.
const UNENDING_THROUGH: i64 = 2_145_916_800_000;

/// The calendar file of `events`, a `Map<Uuid, CalendarEvent>`, stamped
/// `stamp`, an `Instant`.
pub fn write(events: &Value, stamp: &Value) -> Result<Value, Fault> {
    let (Value::Map(entries), Value::Instant(stamp)) = (events, stamp) else {
        return Err(Fault::Shape);
    };
    let mut listed: Vec<(Rc<str>, Event)> = Vec::with_capacity(entries.len());
    for (uid, event) in entries.iter() {
        let (Value::Uuid(uid), Value::Record(record)) = (uid, event) else {
            return Err(Fault::Shape);
        };
        listed.push((uid.clone(), crate::event::event(record)?));
    }
    // Each zone's span, by its IANA name so the file lists them in order.
    let mut spans: BTreeMap<&'static str, (u32, i64, i64)> = BTreeMap::new();
    for (_, event) in &listed {
        let When::Timed { start, end, zone } = event.when else {
            continue;
        };
        let (from, until) = (
            temporal::local_instant(start, zone)?,
            temporal::local_instant(end, zone)?,
        );
        let mut to = until;
        if let Some(rule) = &event.recurrence {
            to = match temporal::last_occurrence(rule)? {
                Some(last) => to.max(last.saturating_add(until - from)),
                None => to.max(UNENDING_THROUGH),
            };
        }
        let (_, name) = jadpo_std::ZONES
            .get(usize::try_from(zone).map_err(|_| Fault::Shape)?)
            .ok_or(Fault::Shape)?;
        let span = spans.entry(name).or_insert((zone, from, to));
        span.1 = span.1.min(from);
        span.2 = span.2.max(to);
    }
    let zones = spans
        .into_values()
        .map(|(zone, from, to)| {
            Ok(ZoneRules {
                zone,
                observances: temporal::observances(zone, from, to)?,
            })
        })
        .collect::<Result<Vec<_>, Fault>>()?;
    let events: Vec<(&str, &Event)> = listed.iter().map(|(uid, event)| (&**uid, event)).collect();
    let file = calendar_file::write(&zones, &events, *stamp).ok_or(Fault::TimeRange)?;
    Ok(Value::Bytes(Rc::from(file.into_bytes())))
}

#[cfg(test)]
mod tests {
    use std::io::BufReader;

    use super::*;

    const HALF_TERM: &str = "0b7c6f1e-5d0a-4c39-9a52-3f1d2e8a4b61";
    const NIGHT_SHIFT: &str = "6f2d9c84-1e3b-4a7d-8c55-9b0e7a2f3d18";

    fn event(text: &str) -> Value {
        crate::event::read_event(text).unwrap_or_else(|| panic!("`{text}` is an event"))
    }

    fn events(entries: &[(&str, &str)]) -> Value {
        Value::Map(Rc::new(
            entries
                .iter()
                .map(|(uid, text)| (Value::Uuid(Rc::from(*uid)), event(text)))
                .collect(),
        ))
    }

    fn stamp(text: &str) -> Value {
        Value::Instant(jadpo_std::instant_millis(text).expect("an instant"))
    }

    fn file(entries: &[(&str, &str)], at: &str) -> String {
        match write(&events(entries), &stamp(at)) {
            Ok(Value::Bytes(bytes)) => String::from_utf8(bytes.to_vec()).expect("UTF-8"),
            other => panic!("{other:?}"),
        }
    }

    const WALK: &str = "BEGIN:VEVENT\nDTSTART;VALUE=DATE:20261024\nDTEND;VALUE=DATE:20261027\nSUMMARY:Half-term walk\nLOCATION:Keswick\\, Cumbria\nEND:VEVENT";
    const SHIFT: &str = "BEGIN:VEVENT\nDTSTART;TZID=Europe/London:20261024T220000\nDTEND;TZID=Europe/London:20261025T020000\nSUMMARY:Night shift\nDESCRIPTION:Keys at the front desk\\; sign in\\, then out\nRRULE:FREQ=WEEKLY;COUNT=4\nEND:VEVENT";

    #[test]
    fn a_file_holds_each_event_under_its_uid_with_its_zone_and_stamp() {
        let written = file(
            &[(NIGHT_SHIFT, SHIFT), (HALF_TERM, WALK)],
            "2026-10-20T18:00:00.750Z",
        );
        assert_eq!(
            written,
            [
                "BEGIN:VCALENDAR",
                "VERSION:2.0",
                "PRODID:-//Jadpo//Jadpo//EN",
                // British Summer Time, in effect when the shift starts,
                // and the clocks going back the night of its first.
                "BEGIN:VTIMEZONE",
                "TZID:Europe/London",
                "BEGIN:DAYLIGHT",
                "DTSTART:20260329T010000",
                "TZOFFSETFROM:+0000",
                "TZOFFSETTO:+0100",
                "TZNAME:BST",
                "END:DAYLIGHT",
                "BEGIN:STANDARD",
                "DTSTART:20261025T020000",
                "TZOFFSETFROM:+0100",
                "TZOFFSETTO:+0000",
                "TZNAME:GMT",
                "END:STANDARD",
                "END:VTIMEZONE",
                // In the map's order, the canonical order of the UIDs.
                "BEGIN:VEVENT",
                &format!("UID:{HALF_TERM}"),
                "DTSTAMP:20261020T180000Z",
                "DTSTART;VALUE=DATE:20261024",
                "DTEND;VALUE=DATE:20261027",
                "SUMMARY:Half-term walk",
                "LOCATION:Keswick\\, Cumbria",
                "END:VEVENT",
                "BEGIN:VEVENT",
                &format!("UID:{NIGHT_SHIFT}"),
                "DTSTAMP:20261020T180000Z",
                "DTSTART;TZID=Europe/London:20261024T220000",
                "DTEND;TZID=Europe/London:20261025T020000",
                "SUMMARY:Night shift",
                "DESCRIPTION:Keys at the front desk\\; sign in\\, then out",
                "RRULE:FREQ=WEEKLY;COUNT=4",
                "END:VEVENT",
                "END:VCALENDAR",
                "",
            ]
            .join("\r\n")
        );
        // The same events and stamp give the same bytes.
        assert_eq!(
            written,
            file(
                &[(HALF_TERM, WALK), (NIGHT_SHIFT, SHIFT)],
                "2026-10-20T18:00:00Z"
            )
        );
    }

    #[test]
    fn an_empty_map_is_a_calendar_with_no_events() {
        assert_eq!(
            file(&[], "2026-10-20T18:00:00Z"),
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Jadpo//Jadpo//EN\r\nEND:VCALENDAR\r\n"
        );
    }

    #[test]
    fn rfc_5545_s_new_york_observances_are_the_zone_s_own() {
        // RFC 5545 3.6.5's New York zone from 2007: daylight time from
        // 02:00 on the second Sunday in March, standard time from 02:00
        // on the first Sunday in November.
        let meeting = "BEGIN:VEVENT\nDTSTART;TZID=America/New_York:20070201T090000\nDTEND;TZID=America/New_York:20071201T100000\nSUMMARY:Review\nEND:VEVENT";
        let written = file(&[(HALF_TERM, meeting)], "2007-01-01T00:00:00Z");
        for observance in [
            "BEGIN:DAYLIGHT\r\nDTSTART:20070311T020000\r\nTZOFFSETFROM:-0500\r\nTZOFFSETTO:-0400\r\nTZNAME:EDT\r\nEND:DAYLIGHT",
            "BEGIN:STANDARD\r\nDTSTART:20071104T020000\r\nTZOFFSETFROM:-0400\r\nTZOFFSETTO:-0500\r\nTZNAME:EST\r\nEND:STANDARD",
        ] {
            assert!(written.contains(observance), "{written}");
        }
        // A recurrence that never ends has the zone's changes through
        // 2037, and none after.
        let weekly = "BEGIN:VEVENT\nDTSTART;TZID=America/New_York:20260105T090000\nDTEND;TZID=America/New_York:20260105T100000\nSUMMARY:Stand-up\nRRULE:FREQ=WEEKLY\nEND:VEVENT";
        let written = file(&[(HALF_TERM, weekly)], "2026-01-01T00:00:00Z");
        assert!(written.contains("DTSTART:20371101T020000"), "{written}");
        assert!(!written.contains("DTSTART:2038"), "{written}");
        assert_eq!(written.matches("BEGIN:DAYLIGHT").count(), 12);
        assert_eq!(written.matches("BEGIN:STANDARD").count(), 13);
    }

    #[test]
    fn a_zone_whose_clocks_never_change_has_one_observance() {
        let call = "BEGIN:VEVENT\nDTSTART;TZID=UTC:20261024T220000\nDTEND;TZID=UTC:20261024T230000\nSUMMARY:Call\nEND:VEVENT";
        let written = file(&[(HALF_TERM, call)], "2026-10-20T18:00:00Z");
        assert!(
            written.contains("BEGIN:VTIMEZONE\r\nTZID:UTC\r\nBEGIN:STANDARD\r\nDTSTART:19700101T000000\r\nTZOFFSETFROM:+0000\r\nTZOFFSETTO:+0000\r\nTZNAME:UTC\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n"),
            "{written}"
        );
    }

    #[test]
    fn an_event_with_no_day_after_its_last_is_out_of_range() {
        let last = Value::record(
            jadpo_std::standard::events::CALENDAR_EVENT,
            vec![
                ("summary".into(), Value::text("The end")),
                ("first_day".into(), Value::Date(jadpo_std::DATE_MAX)),
                ("last_day".into(), Value::Date(jadpo_std::DATE_MAX)),
                ("start".into(), Value::None),
                ("end".into(), Value::None),
                ("zone".into(), Value::None),
                ("location".into(), Value::None),
                ("description".into(), Value::None),
                ("recurrence".into(), Value::None),
            ],
        );
        let map = Value::Map(Rc::new(
            [(Value::Uuid(Rc::from(HALF_TERM)), last)]
                .into_iter()
                .collect(),
        ));
        assert_eq!(
            write(&map, &stamp("2026-10-20T18:00:00Z")),
            Err(Fault::TimeRange)
        );
    }

    /// The file read back by ical-rs, a parser Jadpo didn't write: each
    /// line unfolded, every property and parameter as written. (Its line
    /// reader trims each line's end, so no example folds after a space.)
    #[test]
    fn a_calendar_parser_reads_the_file_back() {
        let tea = "BEGIN:VEVENT\nDTSTART;VALUE=DATE:20260801\nDTEND;VALUE=DATE:20260802\nSUMMARY:Lakeside tea\nDESCRIPTION:Tea on the terrace\\, then round the lake to the little old caf\u{e9} for cr\u{e8}me br\u{fb}l\u{e9}e and a long sit in the sun by the water\nEND:VEVENT";
        let written = file(
            &[
                (HALF_TERM, WALK),
                (NIGHT_SHIFT, SHIFT),
                ("9c1e2f3a-4b5c-4d6e-8f70-81a2b3c4d5e6", tea),
            ],
            "2026-10-20T18:00:00Z",
        );
        assert!(written.contains("caf\r\n \u{e9} for"), "{written}");
        let mut calendars = ical::IcalParser::new(BufReader::new(written.as_bytes()));
        let calendar = calendars
            .next()
            .expect("a calendar")
            .expect("the calendar parses");
        assert!(calendars.next().is_none());
        let value = |properties: &[ical::property::Property], name: &str| -> Option<String> {
            properties
                .iter()
                .find(|property| property.name == name)
                .and_then(|property| property.value.clone())
        };
        assert_eq!(
            value(&calendar.properties, "VERSION").as_deref(),
            Some("2.0")
        );
        assert_eq!(
            value(&calendar.properties, "PRODID").as_deref(),
            Some("-//Jadpo//Jadpo//EN")
        );
        assert_eq!(calendar.timezones.len(), 1);
        let london = &calendar.timezones[0];
        assert_eq!(
            value(&london.properties, "TZID").as_deref(),
            Some("Europe/London")
        );
        assert_eq!(london.transitions.len(), 2);
        assert_eq!(calendar.events.len(), 3);
        let uids: Vec<_> = calendar
            .events
            .iter()
            .map(|event| value(&event.properties, "UID"))
            .collect();
        assert_eq!(
            uids,
            [
                Some(HALF_TERM.to_string()),
                Some(NIGHT_SHIFT.to_string()),
                Some("9c1e2f3a-4b5c-4d6e-8f70-81a2b3c4d5e6".to_string())
            ]
        );
        for event in &calendar.events {
            assert_eq!(
                value(&event.properties, "DTSTAMP").as_deref(),
                Some("20261020T180000Z")
            );
        }
        // Each event's own lines, unfolded, are its canonical text's.
        for (parsed, text) in calendar.events.iter().zip([WALK, SHIFT, tea]) {
            let lines: Vec<String> = text
                .lines()
                .filter(|line| !line.starts_with("BEGIN:") && !line.starts_with("END:"))
                .map(str::to_string)
                .collect();
            let read: Vec<String> = parsed
                .properties
                .iter()
                .filter(|property| property.name != "UID" && property.name != "DTSTAMP")
                .map(|property| {
                    let params = property
                        .params
                        .iter()
                        .flatten()
                        .map(|(name, values)| format!(";{name}={}", values.join(",")))
                        .collect::<String>();
                    format!(
                        "{}{params}:{}",
                        property.name,
                        property.value.clone().unwrap_or_default()
                    )
                })
                .collect();
            assert_eq!(read, lines);
        }
    }
}
