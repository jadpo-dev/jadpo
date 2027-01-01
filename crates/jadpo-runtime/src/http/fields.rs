//! What an answer is given with beyond a box to type in (area 22, "What
//! each answer is asked with"), and the small script that makes some of
//! them easier. Each is one of the browser's own controls, which works and
//! is sent the same without the script.

use jadpo_std::Num;
use jadpo_std::http::RouteTable;
use jadpo_std::pages::{Asks, Control, PageField};
use jadpo_value::Value;

use super::forms::{Answers, Reader};
use super::parts::{Asked, Room};

/// The script. A page with nothing in it to help is sent none.
pub const FIELDS: &str = include_str!("fields.min.js");
/// Where it is served, by the start of its SHA-256, and all of that.
pub(super) const FIELDS_PATH: &str = "/_jadpo/fields-64cf42c2.js";
pub(super) const FIELDS_HASH: &str = "sha256-ZM9CwrkD0XtfQFkgGdcXY59dK9i/WVkNFvJbQKcM8Ik=";

/// Text that may be longer than this is written in a box of several lines,
/// and says how much more there is room for.
const ONE_LINE: u64 = 200;

/// The most steps between a number's limits for there to be buttons that
/// step it: past that, typing is quicker.
const STEPS: i64 = 100;

/// More choices than this in a list that opens can be searched.
pub(super) const SEARCHED: usize = 15;

/// The limits of the whole number `asked` takes, when they are few enough
/// steps apart to step between.
fn steps(asked: &PageField) -> Option<(i64, i64)> {
    asked.shown_as.is_none().then_some(())?;
    matches!(asked.asks, Asks::Whole { .. }).then_some(())?;
    asked
        .limits
        .filter(|(min, max)| max.checked_sub(*min).is_some_and(|apart| apart <= STEPS))
}

/// The most characters `asked` takes, when that is more than a line.
pub(super) fn long(asked: &PageField) -> Option<u64> {
    matches!(asked.asks, Asks::Text).then_some(())?;
    asked.most.filter(|most| *most > ONE_LINE)
}

/// Whether the script makes `asked` easier to answer.
fn helped(asked: &PageField) -> bool {
    let listed = match &asked.asks {
        Asks::Value { values, .. } => values.len() > SEARCHED,
        // How many there are is known once they are listed.
        Asks::Record(choices) => choices.component.is_none() && choices.photo.is_none(),
        Asks::File(_) => true,
        _ => false,
    };
    let shown = matches!(asked.shown_as, Some(Control::Slider | Control::Code));
    listed || shown || steps(asked).is_some() || long(asked).is_some()
}

/// Whether the pages of the journey or page `name` have such an answer.
pub(super) fn on(table: &RouteTable, name: &str) -> bool {
    let pages = table.pages.iter().filter(|page| page.name == name);
    let forms = table.forms.iter().filter(|form| form.name == name);
    pages
        .flat_map(|page| {
            let asked = page.buttons().flat_map(|button| &button.fields);
            asked.chain(page.find.iter().flat_map(|find| &find.fields))
        })
        .chain(forms.flat_map(|form| form.steps.iter().flat_map(|step| &step.fields)))
        .any(helped)
}

/// Whether any page has.
pub(super) fn any(table: &RouteTable) -> bool {
    let names = table.pages.iter().map(|page| &page.name);
    let forms = table.forms.iter().map(|form| &form.name);
    names.chain(forms).any(|name| on(table, name))
}

/// What `count` stars of `limit` are called.
pub(super) fn stars(reader: Reader<'_>, count: i64, limit: i64) -> Option<String> {
    let says = |number: i64| reader.shows(&Value::Int(number));
    let (count, limit) = says(count).zip(says(limit))?;
    reader.own("page_stars", &[("count", &count), ("limit", &limit)])
}

/// The low end of the range `asked` is the high end of, when `answers` give
/// the high end as before it.
pub(super) fn backwards<'a>(asked: &'a PageField, answers: &'a Answers) -> Option<&'a str> {
    let low = answers.get(asked.from.as_deref()?);
    let high = answers.get(&asked.name);
    let before = match &asked.asks {
        _ if low.is_empty() || high.is_empty() => false,
        Asks::Whole { .. } | Asks::Decimal => {
            let (low, high) = Num::parse(low).zip(Num::parse(high))?;
            high.compare(low).is_lt()
        }
        // As ISO 8601 writes dates and times, which is in their own order.
        _ => high < low,
    };
    before.then_some(low)
}

/// What `asked` is answered with when something suits it better than a box;
/// `None` within when its words can't be written. `search` is whether a page
/// is searched by it.
#[allow(clippy::option_option)]
pub(super) fn control(
    reader: Reader<'_>,
    asked: &PageField,
    answers: &Answers,
    search: bool,
) -> Option<Option<Asked>> {
    let value = match answers.get(&asked.name) {
        "" => asked.default.as_deref().unwrap_or_default(),
        answer => answer,
    }
    .to_string();
    match asked.shown_as {
        Some(Control::Slider) => {
            let ends = asked.limits?;
            let says = |limit: i64| reader.shows(&Value::Int(limit));
            let said = says(ends.0).zip(says(ends.1));
            return Some(said.map(|said| Asked::Slider { ends, said, value }));
        }
        Some(Control::Stars) => {
            let (min, max) = asked.limits?;
            let stars = (min..=max)
                .map(|star| Some((star, stars(reader, star, max)?, star.to_string() == value)));
            return Some(stars.collect::<Option<_>>().map(Asked::Stars));
        }
        Some(Control::Code) => {
            return Some(Some(Asked::Code {
                most: asked.most?,
                digits: asked.digits,
                value,
            }));
        }
        None => {}
    }
    // What a page is searched by may be left open, which these can't be.
    if search {
        return None;
    }
    match &asked.asks {
        // One that is off until someone says otherwise.
        Asks::Flag if asked.default.is_some() => Some(Some(Asked::Switch(value == "yes"))),
        Asks::Whole { .. } => {
            let ends = steps(asked)?;
            Some(Some(Asked::Stepper { ends, value }))
        }
        _ => None,
    }
}

/// What the first and the last day of a date range are sent as.
pub(super) const ENDS: [&str; 2] = ["start", "end"];

/// A date range: its first day, and its last.
pub(super) fn dates(reader: Reader<'_>, asked: &PageField, answers: &Answers) -> Option<Asked> {
    let ends = ENDS.iter().zip(["page_from", "page_to"]);
    let ends = ends.map(|(end, called)| {
        let day = answers.get(&format!("{}.{end}", asked.name));
        Some((*end, reader.own(called, &[])?, day.to_string()))
    });
    Some(Asked::Dates(ends.collect::<Option<_>>()?))
}

/// The most a box of several lines takes, and what the script says instead,
/// how much more there is room for; `None` within when there is no most.
#[allow(clippy::option_option)]
pub(super) fn room(reader: Reader<'_>, asked: &PageField) -> Option<Option<Room>> {
    let Some(most) = long(asked) else {
        return Some(None);
    };
    let limit = reader.shows(&Value::Int(i64::try_from(most).ok()?))?;
    Some(Some(Room {
        most,
        left: reader.own("page_characters_left", &[("count", "{count}")])?,
        limit: reader.own("page_answer_too_long", &[("limit", &limit)])?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_is_named_by_what_is_in_it() {
        let hash = jadpo_value::hash::sha256(FIELDS.as_bytes());
        let start: String = hash
            .iter()
            .take(4)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(FIELDS_PATH, format!("/_jadpo/fields-{start}.js"));
        let whole = jadpo_value::encoding::to_base64(&hash);
        assert_eq!(FIELDS_HASH, format!("sha256-{whole}"));
    }
}
