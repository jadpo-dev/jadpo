//! A calendar file (area 19, "Calendar files"; chunk L2c): RFC 5545's
//! `VCALENDAR` of `CalendarEvent`s, as `icalendar.write` gives it. This is
//! the text alone, shared by both executors; `jadpo-value` works out each
//! zone's observances from the time zone database it bundles and hands
//! them here.
//!
//! The file is the calendar's properties, a `VTIMEZONE` for each zone a
//! timed event is in, then each event's `VEVENT`: its canonical text
//! ([`super::events`]) with the `UID` and `DTSTAMP` the app gives it after
//! `BEGIN:VEVENT`. Every content line ends with a carriage return and a
//! line feed, and one longer than 75 octets is folded (RFC 5545 3.1):
//! broken before its 76th octet, or before the character that octet is
//! part of, so a UTF-8 sequence is never split, and carried on after one
//! space on the next line, which holds 74 octets more.

use super::events::{Event, escape};
use crate::ZONES;

/// The `PRODID` of every calendar file Jadpo writes, a formal public
/// identifier as RFC 5545 3.7.3 suggests: the same in every release, so
/// a file's bytes don't change with the compiler's version.
pub const PRODUCT: &str = "-//Jadpo//Jadpo//EN";

/// The longest a content line is, in octets, before it is folded.
const LINE_OCTETS: usize = 75;

/// One of a zone's observances in its `VTIMEZONE` (RFC 5545 3.6.5): a
/// change of its clocks, or the offset in effect before the first change
/// the file needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observance {
    /// A `DAYLIGHT` observance rather than a `STANDARD` one.
    pub daylight: bool,
    /// When it starts, in the local time of the offset before it: seconds
    /// since 1970-01-01T00:00:00 on that clock.
    pub onset: i64,
    /// The offset from UTC before it and from it on, in seconds.
    pub offset_from: i32,
    pub offset_to: i32,
    /// Its abbreviation, `BST`; `+03` for a zone with none.
    pub name: String,
}

/// A zone's observances, by its place among `Zone`'s variants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZoneRules {
    pub zone: u32,
    pub observances: Vec<Observance>,
}

/// The calendar file of `events`, each under its `UID`, in the order
/// given, every one stamped `stamp` (milliseconds since 1970-01-01T00:00:00Z,
/// written to the second), with a `VTIMEZONE` for each of `zones`, in the
/// order given. `None` when an event has no text, an all-day event whose
/// last day has no day after it, or a zone or a time is out of range.
pub fn write(zones: &[ZoneRules], events: &[(&str, &Event)], stamp: i64) -> Option<String> {
    let mut file = String::new();
    for line in ["BEGIN:VCALENDAR", "VERSION:2.0"] {
        push_line(&mut file, line);
    }
    push_line(&mut file, &format!("PRODID:{PRODUCT}"));
    for rules in zones {
        let (_, iana) = ZONES.get(usize::try_from(rules.zone).ok()?)?;
        push_line(&mut file, "BEGIN:VTIMEZONE");
        push_line(&mut file, &format!("TZID:{iana}"));
        for observance in &rules.observances {
            let kind = if observance.daylight {
                "DAYLIGHT"
            } else {
                "STANDARD"
            };
            push_line(&mut file, &format!("BEGIN:{kind}"));
            push_line(
                &mut file,
                &format!("DTSTART:{}", local_date_time(observance.onset)?),
            );
            push_line(
                &mut file,
                &format!("TZOFFSETFROM:{}", utc_offset(observance.offset_from)),
            );
            push_line(
                &mut file,
                &format!("TZOFFSETTO:{}", utc_offset(observance.offset_to)),
            );
            push_line(&mut file, &format!("TZNAME:{}", escape(&observance.name)));
            push_line(&mut file, &format!("END:{kind}"));
        }
        push_line(&mut file, "END:VTIMEZONE");
    }
    let stamp = format!("{}Z", local_date_time(stamp.div_euclid(1000))?);
    for (uid, event) in events {
        let text = event.text()?;
        let mut lines = text.split('\n');
        push_line(&mut file, lines.next()?);
        push_line(&mut file, &format!("UID:{uid}"));
        push_line(&mut file, &format!("DTSTAMP:{stamp}"));
        for line in lines {
            push_line(&mut file, line);
        }
    }
    push_line(&mut file, "END:VCALENDAR");
    Some(file)
}

/// `line` folded and ended with CRLF onto `file` (RFC 5545 3.1).
pub fn push_line(file: &mut String, line: &str) {
    let mut rest = line;
    let mut room = LINE_OCTETS;
    while rest.len() > room {
        // The last character boundary at or before `room` octets, which
        // a character of at most four octets leaves well above 0.
        let mut cut = room;
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        file.push_str(&rest[..cut]);
        file.push_str("\r\n ");
        rest = &rest[cut..];
        room = LINE_OCTETS - 1;
    }
    file.push_str(rest);
    file.push_str("\r\n");
}

/// Seconds since 1970-01-01T00:00:00 as RFC 5545's basic date and time,
/// `20261025T020000`.
fn local_date_time(seconds: i64) -> Option<String> {
    let day = i32::try_from(seconds.div_euclid(86_400)).ok()?;
    let clock = seconds.rem_euclid(86_400);
    let (year, month, day) = crate::civil_date(day);
    if !(0..=9999).contains(&year) {
        return None;
    }
    Some(format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}",
        clock / 3600,
        clock / 60 % 60,
        clock % 60
    ))
}

/// An offset from UTC as RFC 5545 3.3.14 writes one, `+0100`, with its
/// seconds only where it has some, `-001915`.
fn utc_offset(seconds: i32) -> String {
    let sign = if seconds < 0 { '-' } else { '+' };
    let seconds = seconds.unsigned_abs();
    let (hours, minutes, rest) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if rest == 0 {
        format!("{sign}{hours:02}{minutes:02}")
    } else {
        format!("{sign}{hours:02}{minutes:02}{rest:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folded(line: &str) -> String {
        let mut file = String::new();
        push_line(&mut file, line);
        file
    }

    #[test]
    fn a_long_line_is_folded_at_75_octets_and_never_inside_a_character() {
        // RFC 5545 3.1: a line of at most 75 octets is written as it is.
        let fits = format!("SUMMARY:{}", "a".repeat(67));
        assert_eq!(fits.len(), 75);
        assert_eq!(folded(&fits), format!("{fits}\r\n"));
        // One octet more is folded after the 75th, the next line starting
        // with a space.
        let over = format!("SUMMARY:{}", "a".repeat(68));
        assert_eq!(
            folded(&over),
            format!("SUMMARY:{}\r\n a\r\n", "a".repeat(67))
        );
        // A character whose octets would cross the 75th starts the next
        // line whole: `é` is two octets, the 75th and 76th.
        let cafe = "DESCRIPTION:Tea on the terrace\\, then round the lake to the little old caf\u{e9} for cr\u{e8}me br\u{fb}l\u{e9}e and a long sit in the sun by the water";
        assert_eq!(cafe.as_bytes()[74], 0xc3);
        let lines = folded(cafe);
        assert_eq!(
            lines,
            "DESCRIPTION:Tea on the terrace\\, then round the lake to the little old caf\r\n \u{e9} for cr\u{e8}me br\u{fb}l\u{e9}e and a long sit in the sun by the water\r\n"
        );
        // Unfolding gives the line back (RFC 5545 3.1: a CRLF and one
        // space removed), and no line passes 75 octets.
        assert_eq!(lines.trim_end_matches("\r\n").replace("\r\n ", ""), cafe);
        // Continuation lines hold 74 octets after their space, and a line
        // of four-octet characters breaks between them.
        let emoji = format!("SUMMARY:{}", "\u{1f382}".repeat(40));
        let lines = folded(&emoji);
        for line in lines.split("\r\n").filter(|line| !line.is_empty()) {
            assert!(line.len() <= 75, "`{line}`");
        }
        assert_eq!(lines.trim_end_matches("\r\n").replace("\r\n ", ""), emoji);
    }

    #[test]
    fn offsets_and_times_are_written_as_rfc_5545_writes_them() {
        assert_eq!(utc_offset(3600), "+0100");
        assert_eq!(utc_offset(0), "+0000");
        assert_eq!(utc_offset(-5 * 3600), "-0500");
        assert_eq!(utc_offset(-75), "-000115");
        assert_eq!(utc_offset(19_800), "+0530");
        // RFC 5545 3.6.5's New York observance starts at 02:00 local.
        let onset = i64::from(crate::date_number("2007-11-04").unwrap()) * 86_400 + 7200;
        assert_eq!(local_date_time(onset).as_deref(), Some("20071104T020000"));
    }
}
