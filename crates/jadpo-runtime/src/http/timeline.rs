//! The stages a page's record has been through (area 22, "Showing
//! records"), the first at the top, each with when it was. The last is
//! where the record is now.

use jadpo_std::email::escape_html;
use jadpo_std::pages::PageTimeline;
use jadpo_value::Value;

use super::forms::Reader;
use super::listing;
use super::pages::field;

/// `timeline` of `record`; nothing for one that lists no stages yet.
pub(super) fn drawn(reader: Reader<'_>, timeline: &PageTimeline, record: &Value) -> Option<String> {
    let Value::List(held) = field(record, &timeline.field)? else {
        return None;
    };
    let mut stages = held
        .iter()
        .map(|one| {
            let at = field(one, &timeline.at)?;
            let when = match at {
                Value::Instant(at) => *at,
                Value::Date(days) => i64::from(*days),
                _ => return None,
            };
            Some((when, at, field(one, &timeline.stage)?))
        })
        .collect::<Option<Vec<_>>>()?;
    // Two at one time stay as the route listed them.
    stages.sort_by_key(|(when, _, _)| *when);
    let Some(last) = stages.len().checked_sub(1) else {
        return Some(String::new());
    };
    let mut out = format!(
        "<section class=\"timeline\"><h2>{}</h2><ol>",
        escape_html(&reader.says(&timeline.words)?)
    );
    for (place, (_, at, stage)) in stages.into_iter().enumerate() {
        let Value::Variant(held) = stage else {
            return None;
        };
        let said = escape_html(&reader.shows(at)?);
        let time = match at {
            Value::Instant(at) => listing::local(*at, &said),
            _ => format!("<span>{said}</span>"),
        };
        out.push_str(&format!(
            "<li{}{}><span>{}</span>{time}</li>",
            listing::tone(&timeline.tones, &held.name),
            if place == last {
                " aria-current=\"step\""
            } else {
                ""
            },
            escape_html(&reader.shows(stage)?)
        ));
    }
    out.push_str("</ol></section>");
    Some(out)
}
