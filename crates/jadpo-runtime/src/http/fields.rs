//! What an answer is given with beyond a box to type in (area 22, "What
//! each answer is asked with"), and the small script that makes some of
//! them easier. Each is one of the browser's own controls, which works and
//! is sent the same without the script.

use jadpo_std::email::escape_html;
use jadpo_std::http::RouteTable;
use jadpo_std::pages::{Asks, PageField};

use super::forms::{Answers, Reader};

/// The script. A page with nothing in it to help is sent none.
pub(super) const FIELDS: &str = include_str!("fields.js");
/// Where it is served, by the start of its SHA-256, and all of that.
pub(super) const FIELDS_PATH: &str = "/_jadpo/fields-61158257.js";
pub(super) const FIELDS_HASH: &str = "sha256-YRWCV9oNHo4QBak1W26VwA1ObxZPLckLZ9URpi4zoR0=";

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
        _ => false,
    };
    listed || steps(asked).is_some() || long(asked).is_some()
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
        .any(|asked| helped(asked))
}

/// Whether any page has.
pub(super) fn any(table: &RouteTable) -> bool {
    let names = table.pages.iter().map(|page| &page.name);
    let forms = table.forms.iter().map(|form| &form.name);
    names.chain(forms).any(|name| on(table, name))
}

/// What is around the question `asked`, whatever it is answered with.
pub(super) struct Around<'a> {
    pub id: &'a str,
    pub label: &'a str,
    /// Its hint and what is wrong with it, drawn, and the attributes of
    /// what it is answered with that point to them.
    pub about: &'a str,
    pub more: &'a str,
}

/// `asked` drawn as something better suited to it than a box, when there is
/// such a thing.
pub(super) fn control(asked: &PageField, answers: &Answers, around: &Around<'_>) -> Option<String> {
    let Around {
        id,
        label,
        about,
        more,
    } = around;
    let name = &asked.name;
    let answer = match answers.get(name) {
        "" => asked.default.as_deref().unwrap_or_default(),
        answer => answer,
    };
    let value = escape_html(answer);
    match &asked.asks {
        // One that is off until someone says otherwise. Off is sent too, as
        // a browser sends nothing for a box that isn't ticked.
        Asks::Flag if asked.default.is_some() => {
            let on = if answer == "yes" { " checked" } else { "" };
            Some(format!(
                "<div class=\"field switch\"><input type=\"checkbox\" role=\"switch\" id=\"{id}\" name=\"{name}\" value=\"yes\"{on}{more}><input type=\"hidden\" name=\"{name}\" value=\"no\"><label for=\"{id}\">{label}</label>{about}</div>"
            ))
        }
        Asks::Whole { .. } => {
            let (min, max) = steps(asked)?;
            Some(format!(
                "<div class=\"field\"><label for=\"{id}\">{label}</label>{about}<div class=\"stepper\"><input id=\"{id}\" name=\"{name}\" type=\"text\" inputmode=\"numeric\" autocomplete=\"off\" data-min=\"{min}\" data-max=\"{max}\" value=\"{value}\"{more}></div></div>"
            ))
        }
        _ => None,
    }
}

/// What goes under a box of several lines: the most it takes, and what the
/// script says instead, how much more there is room for.
pub(super) fn room(reader: Reader<'_>, asked: &PageField, id: &str) -> Option<String> {
    let Some(most) = long(asked) else {
        return Some(String::new());
    };
    let limit = reader.shows(&jadpo_value::Value::Int(i64::try_from(most).ok()?))?;
    let says = reader.own("page_characters_left", &[("count", "{count}")])?;
    Some(format!(
        "<p class=\"hint\" id=\"{id}-most\" data-count=\"{most}\" data-says=\"{}\"><span>{}</span></p>",
        escape_html(&says),
        escape_html(&reader.own("page_answer_too_long", &[("limit", &limit)])?)
    ))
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
