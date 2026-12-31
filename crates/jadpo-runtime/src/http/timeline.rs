//! The stages a page's record has been through (area 22, "Showing
//! records"), the first at the top, each with when it was. The last is
//! where the record is now.

use jadpo_std::pages::PageTimeline;
use jadpo_value::Value;

use super::forms::Reader;
use super::listing;
use super::pages::field;
use super::parts::{Been, Part};

/// `timeline` of `record`; `None` within for one that lists no stages yet.
#[allow(clippy::option_option)]
pub(super) fn of<'p>(
    reader: Reader<'_>,
    timeline: &PageTimeline,
    record: &Value,
) -> Option<Option<Part<'p>>> {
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
    if stages.is_empty() {
        return Some(None);
    }
    // Two at one time stay as the route listed them.
    stages.sort_by_key(|(when, _, _)| *when);
    let stages = stages
        .into_iter()
        .map(|(_, at, stage)| {
            let Value::Variant(held) = stage else {
                return None;
            };
            Some(Been {
                stage: reader.shows(stage)?,
                when: listing::said(reader, at)?,
                tone: listing::tone(&timeline.tones, &held.name),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Some(Part::Timeline {
        title: reader.says(&timeline.words)?,
        stages,
    }))
}
