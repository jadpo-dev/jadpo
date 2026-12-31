//! Stand-ins: what a page's report says in place of what someone typed or
//! a record's words (area 17, "A page's report"; chunk PG12).
//!
//! A page is reported without being asked to be, and what is typed on it
//! may be anything, so no answer someone typed is logged as it was, marked
//! `personal:` or not. Its shape is, since that is often what went wrong: a
//! letter stands for a letter of the same case, an accented one for an
//! accented one, a digit for a digit, and punctuation, spaces and lines'
//! ends stay. A number keeps its sign, digits and places and a date is a
//! date, each on the same side of what it is held to as what was typed, so
//! code that compares it takes the same way.
//!
//! One value has one stand-in throughout a report, so two that were equal
//! still are: a number or a date a record holds that was typed in the same
//! request is hidden as the one typed is, and so is one in a field of the
//! name of one the app asks for ([`StandIns::met`]). A typed number saved
//! under another name on an earlier visit, or one worked out from it, can't
//! be told from the app's own. Each is drawn from the host's
//! randomness, whatever was typed, so none can be worked back.
//!
//! What one open page is sent is hidden an answer at a time, and has to say
//! the same of the same value each time ([`StandIns::of_page`]; chunk PG16).
//! There each is drawn from a hash of the value under a key made from the
//! page's id, which its browser and the app's own database have and no
//! report or log does.

use std::cell::RefCell;
use std::collections::BTreeMap;

use jadpo_std::{Num, Rules};
use jadpo_value::{Decimal, Value};

use crate::Host;

/// The longest text a report keeps the shape of, in bytes.
pub(crate) const MOST_TEXT: usize = 16 * 1024;

const DAY_MS: i64 = 86_400_000;
/// How far from today a date's stand-in may be: long enough for a
/// birthday, whatever the date typed.
const DAYS_BEFORE: u64 = 36_500;
const DAYS_AFTER: u64 = 3_650;

/// The stand-ins of one report.
pub(crate) struct StandIns<'h> {
    host: &'h dyn Host,
    /// The day it was on the request's clock.
    today: i32,
    texts: RefCell<BTreeMap<String, String>>,
    /// Each number typed, and what stands for it.
    numbers: RefCell<Vec<(Num, Num)>>,
    dates: RefCell<Vec<(i32, i32)>>,
    /// The key each is drawn under, and what is drawn from now, for a page's.
    page: Option<([u8; 32], RefCell<Option<blake3::OutputReader>>)>,
}

impl std::fmt::Debug for StandIns<'_> {
    /// Never what they stand for.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StandIns").finish_non_exhaustive()
    }
}

/// What someone typed, as a report says it.
#[derive(Debug)]
pub(crate) struct Typed {
    /// What stands for it; `None` for a text too long to keep.
    pub value: Option<String>,
    /// What mattered about it: never what it was, nor by how much.
    pub said: Vec<&'static str>,
}

/// What a field someone types in is read as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Text,
    Number,
    Date,
}

impl<'h> StandIns<'h> {
    pub fn new(host: &'h dyn Host, now: i64) -> StandIns<'h> {
        StandIns {
            host,
            today: i32::try_from(now.div_euclid(DAY_MS)).unwrap_or_default(),
            texts: RefCell::default(),
            numbers: RefCell::default(),
            dates: RefCell::default(),
            page: None,
        }
    }

    /// Those of what the open page `id` is sent, the same in each answer.
    pub fn of_page(host: &'h dyn Host, now: i64, id: &[u8; 16]) -> StandIns<'h> {
        let mut key = blake3::Hasher::new_derive_key("jadpo 2026-12-30 page answers v1");
        key.update(id);
        StandIns {
            page: Some((*key.finalize().as_bytes(), RefCell::default())),
            ..StandIns::new(host, now)
        }
    }

    /// Draws from here on what stands for `value`, a `kind`.
    fn draw_for(&self, kind: &str, value: &str) {
        if let Some((key, drawn)) = &self.page {
            let mut hasher = blake3::Hasher::new_keyed(key);
            hasher.update(kind.as_bytes());
            hasher.update(b"\n");
            hasher.update(value.as_bytes());
            *drawn.borrow_mut() = Some(hasher.finalize_xof());
        }
    }

    /// An id that stands for `id`, one that is personal.
    pub fn id(&self, id: &str) -> String {
        self.draw_for("id", id);
        let mut bytes = [0u8; 16];
        self.fill(&mut bytes);
        // A version 4 id, as one drawn at random is.
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        crate::uuid_text(&bytes)
    }

    /// `value`, a record's, an input's or a provider's, in a field of the
    /// name of one the app asks for a number or a date in: hidden from here
    /// on wherever it is met, since someone may have typed it on an earlier
    /// visit. Its stand-in is on the same side of each limit in `held`.
    pub fn met(&self, value: &Value, held: &[Held]) {
        match value {
            Value::Int(int) => self.number_typed(Num::whole(i128::from(*int)), held),
            Value::Decimal(decimal) => self.number_typed(
                Num {
                    mantissa: decimal.mantissa,
                    scale: decimal.scale,
                },
                held,
            ),
            Value::Date(days) => self.date_typed(*days),
            Value::Instant(ms) if ms.rem_euclid(DAY_MS) == 0 => {
                if let Ok(days) = i32::try_from(ms.div_euclid(DAY_MS)) {
                    self.date_typed(days);
                }
            }
            Value::List(items) => items.iter().for_each(|item| self.met(item, held)),
            Value::Set(items) => items.iter().for_each(|item| self.met(item, held)),
            _ => {}
        }
    }

    /// The number `text` types, in a field whose name the app asks for a
    /// number by with each of `held`.
    pub fn number_met(&self, text: &str, held: &[Held]) {
        if let Some(number) = number(text) {
            self.number_typed(number, held);
        }
    }

    /// `text`, typed in a field of `kind` whose type has `rules`: hidden
    /// from here on wherever it is met.
    pub fn typed<'r>(
        &self,
        kind: Kind,
        text: &str,
        rules: impl Iterator<Item = &'r Rules>,
    ) -> Typed {
        let rules = Held::of(rules);
        let mut said = Vec::new();
        // Whatever it was asked for as, since a record may hold the same as
        // a number or a date.
        let number = number(text);
        let date = jadpo_std::date_number(text);
        if let Some(number) = number {
            self.number_typed(number, std::slice::from_ref(&rules));
        }
        if let Some(date) = date {
            self.date_typed(date);
        }
        match kind {
            Kind::Text => {
                let length = text.chars().count() as u64;
                if rules.min_length.is_some_and(|least| length < least) {
                    said.push("too_short");
                }
                if rules.max_length.is_some_and(|most| length > most) {
                    said.push("too_long");
                }
            }
            Kind::Number => {
                if let Some(number) = number {
                    if rules.min.is_some_and(|min| number.compare(min).is_lt()) {
                        said.push("below_minimum");
                    }
                    if rules.max.is_some_and(|max| number.compare(max).is_gt()) {
                        said.push("above_maximum");
                    }
                    match number.mantissa.signum() {
                        0 => said.push("zero"),
                        -1 => said.push("negative"),
                        _ => {}
                    }
                }
            }
            Kind::Date => {
                if let Some(date) = date {
                    said.push(if date < self.today {
                        "before_today"
                    } else {
                        "today_or_later"
                    });
                }
            }
        }
        Typed {
            value: self.text(text),
            said,
        }
    }

    /// What stands for `text`; `None` when it is too long to keep.
    pub fn text(&self, text: &str) -> Option<String> {
        if text.len() > MOST_TEXT {
            return None;
        }
        if let Some(held) = self.texts.borrow().get(text) {
            return Some(held.clone());
        }
        let known = number(text)
            .filter(|number| number.to_string() == text)
            .and_then(|number| self.stands_for(number))
            .map(|number| number.to_string())
            .or_else(|| {
                let date = jadpo_std::date_number(text)?;
                let date = self.date(date)?;
                Some(jadpo_std::format_date(date))
            });
        self.draw_for("text", text);
        let stand = known.unwrap_or_else(|| {
            // An address's scheme isn't anyone's words, and one without it
            // is no address.
            let scheme = ["https://", "http://"]
                .into_iter()
                .find(|scheme| text.starts_with(scheme))
                .unwrap_or("");
            let rest = text.get(scheme.len()..).unwrap_or("");
            let mut out = String::new();
            // Drawn again when chance gives back what was there, as it may
            // for a word of a letter or two.
            for _ in 0..8 {
                out = rest.chars().map(|c| self.letter(c)).collect();
                if out != rest {
                    break;
                }
            }
            format!("{scheme}{out}")
        });
        self.texts
            .borrow_mut()
            .insert(text.to_string(), stand.clone());
        Some(stand)
    }

    /// `int`, a record's, unless it was typed too: what stands for it.
    pub fn int(&self, int: i64) -> i64 {
        self.stands_for(Num::whole(i128::from(int)))
            .and_then(|number| i64::try_from(number.mantissa).ok())
            .unwrap_or(int)
    }

    /// `decimal`, a record's, unless it was typed too.
    pub fn decimal(&self, decimal: Decimal) -> String {
        let number = Num {
            mantissa: decimal.mantissa,
            scale: decimal.scale,
        };
        self.stands_for(number).unwrap_or(number).to_string()
    }

    /// What stands for the date `days`, when it was typed.
    pub fn date(&self, days: i32) -> Option<i32> {
        self.dates
            .borrow()
            .iter()
            .find(|(typed, _)| *typed == days)
            .map(|(_, stand)| *stand)
    }

    /// `ms`, an instant a record holds, unless it is the start of a date
    /// that was typed.
    pub fn instant(&self, ms: i64) -> i64 {
        i32::try_from(ms.div_euclid(DAY_MS))
            .ok()
            .filter(|_| ms.rem_euclid(DAY_MS) == 0)
            .and_then(|days| self.date(days))
            .map_or(ms, |days| i64::from(days) * DAY_MS)
    }

    /// What stands for `number`, or for one typed with more places that is
    /// kept as `number`, with `number`'s places.
    fn stands_for(&self, number: Num) -> Option<Num> {
        let held = self.numbers.borrow();
        let (_, stand) = held.iter().find(|(typed, _)| {
            typed.compare(number).is_eq()
                || (number.mantissa != 0
                    && typed.scale > number.scale
                    && typed.at_scale(number.scale) == Some(number))
        })?;
        stand.at_scale(number.scale)
    }

    fn date_typed(&self, days: i32) {
        if self.date(days).is_some() {
            return;
        }
        self.draw_for("date", &days.to_string());
        let before = days < self.today;
        let mut stand = days;
        while stand == days {
            stand = if before {
                self.today - 1 - self.below(u128::from(DAYS_BEFORE)) as i32
            } else {
                self.today + self.below(u128::from(DAYS_AFTER)) as i32
            };
        }
        self.dates.borrow_mut().push((days, stand));
    }

    fn number_typed(&self, number: Num, rules: &[Held]) {
        if self.stands_for(number).is_some() {
            return;
        }
        self.draw_for("number", &number.to_string());
        let stand = self.beside(number, rules);
        self.numbers.borrow_mut().push((number, stand));
    }

    /// A number with `number`'s sign, digits and places, on the same side
    /// of each limit of `rules`. Zero is zero: it has no other of its shape.
    fn beside(&self, number: Num, rules: &[Held]) -> Num {
        let one = 10i128.pow(number.scale);
        let size = number.mantissa.abs();
        // As many digits before the point, whatever is after it.
        let (least, most) = match size / one {
            0 => (1, one - 1),
            whole => {
                let top = 10i128.pow(whole.ilog10());
                let most = top.checked_mul(10).and_then(|most| most.checked_mul(one));
                (top * one, most.map_or(LARGEST, |most| most - 1))
            }
        };
        if size == 0 || most < least {
            return number;
        }
        let shape = if number.mantissa < 0 {
            (-most, -least)
        } else {
            (least, most)
        };
        let mut within = shape;
        // What an `Int` holds, too.
        let whole = |limit: i64| (number.scale == 0).then_some(Num::whole(i128::from(limit)));
        let limits = rules
            .iter()
            .flat_map(|held| [held.min, held.max])
            .chain([whole(i64::MIN), whole(i64::MAX)]);
        for (at, limit) in limits.enumerate() {
            let Some(limit) = limit else { continue };
            let low = at % 2 == 0;
            let (floor, ceiling) = around(limit, number.scale);
            let past = if low {
                number.compare(limit).is_lt()
            } else {
                number.compare(limit).is_gt()
            };
            match (low, past) {
                (true, false) => within.0 = within.0.max(ceiling),
                (true, true) => within.1 = within.1.min(ceiling - 1),
                (false, false) => within.1 = within.1.min(floor),
                (false, true) => within.0 = within.0.max(floor + 1),
            }
        }
        // Too few to hide among: its digits alone then.
        if within.1 - within.0 < 2 {
            within = shape;
        }
        let several = u128::try_from(within.1 - within.0).unwrap_or(0) + 1;
        loop {
            let drawn = i128::try_from(self.below(several)).unwrap_or(0);
            let mantissa = within.0 + drawn;
            // Among many, never the one typed; among a few, saying it isn't
            // that one would say too much.
            if several < 100 || mantissa != number.mantissa {
                return Num {
                    mantissa,
                    scale: number.scale,
                };
            }
        }
    }

    /// A letter or digit like `c`; anything else is `c`.
    fn letter(&self, c: char) -> char {
        let of =
            |first: u8, several: u128| char::from(first.saturating_add(self.below(several) as u8));
        match c {
            'a'..='z' => of(b'a', 26),
            'A'..='Z' => of(b'A', 26),
            '0'..='9' => of(b'0', 10),
            c if c.is_alphanumeric() => self.like(c),
            c => c,
        }
    }

    /// A letter of the same alphabet as `c`, one beyond ASCII, with its
    /// case, so an accented letter stays one.
    fn like(&self, c: char) -> char {
        let point = u32::from(c);
        let (first, last) = match point {
            0xC0..=0xFF => (0xC0, 0xFF),
            0x3040..=0x309F => (0x3041, 0x3096),
            0x30A0..=0x30FF => (0x30A1, 0x30FA),
            0x3400..=0x4DBF => (0x3400, 0x4DBF),
            0x4E00..=0x9FFF => (0x4E00, 0x9FFF),
            0xAC00..=0xD7A3 => (0xAC00, 0xD7A3),
            _ => (point & !0xFF, point | 0xFF),
        };
        let kind = |c: char| {
            (
                c.is_alphabetic(),
                c.is_lowercase(),
                c.is_uppercase(),
                c.len_utf8(),
            )
        };
        for _ in 0..256 {
            let drawn = first + self.below(u128::from(last - first) + 1) as u32;
            if let Some(like) = char::from_u32(drawn)
                && like.is_alphanumeric()
                && kind(like) == kind(c)
            {
                return like;
            }
        }
        // One of a kind.
        '\u{fffd}'
    }

    /// A number under `several`, from the host's randomness, or where it
    /// has none from the process's.
    fn below(&self, several: u128) -> u128 {
        let mut bytes = [0u8; 16];
        self.fill(&mut bytes);
        u128::from_le_bytes(bytes) % several.max(1)
    }

    fn fill(&self, bytes: &mut [u8; 16]) {
        if let Some((_, drawn)) = &self.page
            && let Some(drawn) = drawn.borrow_mut().as_mut()
        {
            drawn.fill(bytes);
            return;
        }
        if !self.host.random(bytes) {
            use std::hash::{BuildHasher, Hasher as _};
            for half in bytes.chunks_mut(8) {
                let state = std::collections::hash_map::RandomState::new().build_hasher();
                half.copy_from_slice(&state.finish().to_le_bytes());
            }
        }
    }
}

/// The largest number of 38 digits.
const LARGEST: i128 = 10i128.pow(38) - 1;

/// `limit` in units of `scale` places: the whole number of them at or
/// below it, and at or above it.
fn around(limit: Num, scale: u32) -> (i128, i128) {
    if limit.scale <= scale {
        let factor = 10i128.checked_pow(scale - limit.scale);
        let exact = factor
            .and_then(|factor| limit.mantissa.checked_mul(factor))
            .unwrap_or(if limit.mantissa < 0 {
                -LARGEST
            } else {
                LARGEST
            });
        return (exact, exact);
    }
    let Some(factor) = 10i128.checked_pow(limit.scale - scale) else {
        return (0, 0);
    };
    let floor = limit.mantissa.div_euclid(factor);
    let over = i128::from(limit.mantissa.rem_euclid(factor) != 0);
    (floor, floor + over)
}

/// The number `text` writes in digits, if it is one a value can hold.
fn number(text: &str) -> Option<Num> {
    let plain = text
        .bytes()
        .all(|byte| byte.is_ascii_digit() || matches!(byte, b'-' | b'.' | b'+'));
    let text = text.strip_prefix('+').unwrap_or(text);
    if !plain || text.len() > 40 {
        return None;
    }
    Num::parse(text).filter(|number| number.scale <= 38 && number.mantissa.abs() <= LARGEST)
}

/// The tightest of a type's limits, along its chain.
#[derive(Debug, Default)]
pub(crate) struct Held {
    min: Option<Num>,
    max: Option<Num>,
    min_length: Option<u64>,
    max_length: Option<u64>,
}

impl Held {
    pub fn of<'r>(rules: impl Iterator<Item = &'r Rules>) -> Held {
        let mut held = Held::default();
        for rules in rules {
            if let Some(min) = rules.min
                && held.min.is_none_or(|held| min.compare(held).is_gt())
            {
                held.min = Some(min);
            }
            if let Some(max) = rules.max
                && held.max.is_none_or(|held| max.compare(held).is_lt())
            {
                held.max = Some(max);
            }
            held.min_length = held.min_length.max(rules.min_length);
            held.max_length = match (held.max_length, rules.max_length) {
                (Some(held), Some(own)) => Some(held.min(own)),
                (held, own) => held.or(own),
            };
        }
        held
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemoryHost;

    /// 2026-11-30.
    const TODAY: i32 = 20_787;

    fn standins(host: &MemoryHost) -> StandIns<'_> {
        StandIns::new(host, i64::from(TODAY) * DAY_MS + 5)
    }

    fn rules(min: Option<&str>, max: Option<&str>) -> Rules {
        Rules {
            min: min.and_then(Num::parse),
            max: max.and_then(Num::parse),
            ..Rules::default()
        }
    }

    /// One saved on an earlier visit is hidden by its field's name, within
    /// every limit that name is asked for with, and the same everywhere.
    #[test]
    fn a_number_or_date_met_in_a_field_that_is_asked_for_is_hidden() {
        let host = MemoryHost::default();
        let standins = standins(&host);
        let held = [
            Held::of([rules(Some("1"), Some("90000"))].iter()),
            Held::of([rules(Some("40000"), None)].iter()),
        ];
        standins.met(&Value::Int(48_213), &held);
        let stand = standins.int(48_213);
        assert_ne!(stand, 48_213);
        assert!((40_000..=90_000).contains(&stand), "{stand}");
        assert_eq!(standins.text("48213"), Some(stand.to_string()));
        assert_eq!(standins.int(48_214), 48_214);
        standins.met(&Value::Date(6_364), &[]);
        assert_ne!(standins.date(6_364).expect("hidden"), 6_364);
        standins.met(&Value::Int(0), &held);
        assert_eq!(standins.int(0), 0);
    }

    #[test]
    fn a_text_keeps_its_shape_and_none_of_its_words() {
        let host = MemoryHost::default();
        let standins = standins(&host);
        let typed = "Zoë O'Hara-Li,\n 23 Acacia Rd — СЕМЬ 東京";
        let stand = standins.text(typed).expect("kept");
        assert_ne!(stand, typed);
        assert_eq!(stand.chars().count(), typed.chars().count());
        for (is, was) in stand.chars().zip(typed.chars()) {
            assert_eq!(is.is_alphabetic(), was.is_alphabetic(), "{stand}");
            assert_eq!(is.is_uppercase(), was.is_uppercase(), "{stand}");
            assert_eq!(is.is_numeric(), was.is_numeric(), "{stand}");
            assert_eq!(is.is_ascii(), was.is_ascii(), "{stand}");
            assert!(was.is_alphanumeric() || is == was, "{stand}");
        }
        assert_eq!(standins.text(typed), Some(stand));
        let address = standins.text("https://example.com/ada").expect("kept");
        assert!(address.starts_with("https://"), "{address}");
        assert!(!address.contains("example"), "{address}");
        assert_eq!(standins.text(&"a".repeat(MOST_TEXT + 1)), None);
    }

    #[test]
    fn a_number_keeps_its_digits_and_its_side_of_each_limit() {
        let host = MemoryHost::default();
        for (typed, min, max, said) in [
            ("48213", Some("1"), Some("90000"), &[][..]),
            ("95555", Some("1"), Some("90000"), &["above_maximum"]),
            ("-482", Some("1"), None, &["below_minimum", "negative"]),
            ("2718.28", None, Some("2800"), &[]),
            ("0.004", Some("0.001"), None, &[]),
            ("9223372036854775807", None, None, &[]),
        ] {
            let rules = rules(min, max);
            for _ in 0..50 {
                let standins = standins(&host);
                let given = standins.typed(Kind::Number, typed, [&rules].into_iter());
                assert_eq!(given.said, said, "{typed}");
                let stand = given.value.expect("kept");
                assert_eq!(stand.len(), typed.len(), "{typed}: {stand}");
                let (stand, typed) = (Num::parse(&stand), Num::parse(typed));
                let (stand, typed) = (stand.expect("a number"), typed.expect("a number"));
                if let Some(min) = rules.min {
                    assert_eq!(stand.compare(min).is_lt(), typed.compare(min).is_lt());
                }
                if let Some(max) = rules.max {
                    assert_eq!(stand.compare(max).is_gt(), typed.compare(max).is_gt());
                }
            }
        }
        let standins = standins(&host);
        let given = standins.typed(Kind::Number, "0", std::iter::empty());
        assert_eq!(
            (given.value.as_deref(), given.said),
            (Some("0"), vec!["zero"])
        );
    }

    /// Where few numbers have the shape, which was typed is never said.
    #[test]
    fn a_number_among_few_is_drawn_whatever_was_typed() {
        let host = MemoryHost::default();
        let rules = rules(Some("1"), Some("3"));
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..200 {
            let standins = standins(&host);
            let given = standins.typed(Kind::Number, "2", [&rules].into_iter());
            seen.extend(given.value);
        }
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), ["1", "2", "3"]);
    }

    #[test]
    fn a_date_stays_on_its_side_of_today() {
        let host = MemoryHost::default();
        for (typed, said) in [
            ("1987-06-05", "before_today"),
            ("2026-11-29", "before_today"),
            ("2026-11-30", "today_or_later"),
            ("2031-01-02", "today_or_later"),
        ] {
            for _ in 0..50 {
                let standins = standins(&host);
                let given = standins.typed(Kind::Date, typed, std::iter::empty());
                assert_eq!(given.said, [said]);
                let stand = given.value.expect("kept");
                assert_ne!(stand, typed);
                let days = jadpo_std::date_number(&stand).expect("a date");
                assert_eq!(days < TODAY, said == "before_today", "{stand}");
            }
        }
        // One that is no date keeps its shape.
        let standins = standins(&host);
        let given = standins.typed(Kind::Date, "2026-02-30", std::iter::empty());
        assert!(given.said.is_empty());
        assert_eq!(given.value.expect("kept").matches('-').count(), 2);
    }

    #[test]
    fn what_a_record_holds_is_hidden_as_what_was_typed_is() {
        let host = MemoryHost::default();
        let standins = standins(&host);
        let hours = standins.typed(Kind::Number, "48213", std::iter::empty());
        let hours = hours.value.expect("kept");
        assert_eq!(standins.int(48213).to_string(), hours);
        assert_eq!(standins.text("48213"), Some(hours));
        let budget = standins.typed(Kind::Number, "2718.285", std::iter::empty());
        let budget = Num::parse(&budget.value.expect("kept")).expect("a number");
        // Kept to two places, as its column does.
        let rounded = Num::parse("2718.285").and_then(|typed| typed.at_scale(2));
        let rounded = rounded.expect("two places");
        let kept = standins.decimal(Decimal {
            mantissa: rounded.mantissa,
            scale: 2,
        });
        assert_eq!(Some(kept), budget.at_scale(2).map(|kept| kept.to_string()));
        standins.typed(Kind::Date, "1987-06-05", std::iter::empty());
        let days = jadpo_std::date_number("1987-06-05").expect("a date");
        let stand = standins.date(days).expect("hidden");
        assert_ne!(stand, days);
        assert_eq!(
            standins.instant(i64::from(days) * DAY_MS),
            i64::from(stand) * DAY_MS
        );
        // What wasn't typed is the app's own.
        assert_eq!(standins.int(6), 6);
        assert_eq!(standins.date(1), None);
        assert_eq!(standins.instant(1), 1);
    }
}
